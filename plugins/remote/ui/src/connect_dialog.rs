#[cfg(not(target_family = "wasm"))]
use githunk_logger::app_log;
use githunk_plugin_api::PluginContext;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, SharedString, Window, div, px};
use rust_i18n::t;
use std::path::PathBuf;
use std::rc::Rc;
#[cfg(not(target_family = "wasm"))]
pub use ws_backend::WebSocketOriginBackendProvider;

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ConnectMode {
    Ssh,
    #[cfg(not(target_family = "wasm"))]
    WebSocket,
}

pub(super) fn open_connect_dialog(
    ctx: PluginContext,
    #[cfg(not(target_family = "wasm"))] ws_provider: Option<Rc<WebSocketOriginBackendProvider>>,
    window: &mut Window,
    cx: &mut App,
) {
    let connect_ctx = Rc::new(ctx);
    let connected_ssh_origins: Vec<githunk_core::RepoOrigin> = connect_ctx
        .router
        .connected_origins()
        .into_iter()
        .filter(|origin| origin.is_ssh())
        .collect();
    #[cfg(not(target_family = "wasm"))]
    let connected_web_origins: Vec<githunk_core::RepoOrigin> = connect_ctx
        .router
        .connected_origins()
        .into_iter()
        .filter(|origin| matches!(origin, githunk_core::RepoOrigin::RemoteWeb { .. }))
        .collect();

    let mode_state: Entity<ConnectMode> = cx.new(|_| ConnectMode::Ssh);
    let destination_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(t!("remote_ssh.destination_placeholder").to_string())
    });
    #[cfg(not(target_family = "wasm"))]
    let ws_url_input = cx.new(|cx| {
        InputState::new(window, cx).placeholder(t!("remote_ssh.ws_url_placeholder").to_string())
    });
    #[cfg(not(target_family = "wasm"))]
    let ws_token_input = cx.new(|cx| {
        InputState::new(window, cx)
            .masked(true)
            .placeholder(t!("remote_ssh.ws_token_placeholder").to_string())
    });
    let path_input = cx.new(|cx| {
        InputState::new(window, cx).placeholder(t!("remote_ssh.path_placeholder").to_string())
    });
    let port_input = cx.new(|cx| InputState::new(window, cx).placeholder("22"));
    let socket_input = cx.new(|cx| {
        InputState::new(window, cx).placeholder(t!("remote_ssh.socket_placeholder").to_string())
    });
    let identity_input = cx.new(|cx| {
        InputState::new(window, cx).placeholder(t!("remote_ssh.identity_placeholder").to_string())
    });
    let alias_input = cx.new(|cx| {
        InputState::new(window, cx).placeholder(t!("remote_ssh.alias_placeholder").to_string())
    });
    let save_to_config_state: Entity<bool> = cx.new(|_| false);
    let show_advanced_state: Entity<bool> = cx.new(|_| false);
    let connecting_state: Entity<bool> = cx.new(|_| false);
    let error_state: Entity<Option<String>> = cx.new(|_| None);

    #[cfg(not(target_family = "wasm"))]
    let ssh_config_hosts_state: Entity<
        Option<Vec<githunk_plugin_remote_client::SshConfigHost>>,
    > = cx.new(|_| None);
    #[cfg(not(target_family = "wasm"))]
    {
        let hosts_entity = ssh_config_hosts_state.clone();
        window
            .spawn(cx, async move |cx| {
                let hosts = cx
                    .background_executor()
                    .spawn(async { githunk_plugin_remote_client::load_ssh_config_hosts() })
                    .await;
                let _ = cx.update(|window, cx| {
                    hosts_entity.update(cx, |slot, cx| {
                        *slot = Some(hosts);
                        cx.notify();
                    });
                    window.refresh();
                });
            })
            .detach();
    }

    let dest_for_initial_focus = destination_input.clone();
    let initial_focus = Rc::new(std::cell::Cell::new(true));

    window.open_dialog(cx, move |dialog, window, cx| {
        if initial_focus.replace(false) {
            dest_for_initial_focus.update(cx, |state, cx| state.focus(window, cx));
        }
        use gpui_kit::assets::IconName;
        use gpui_kit::base::StyledExt as _;
        use gpui_kit::component::Icon;
        use gpui_kit::component::checkbox::Checkbox;
        use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
        use gpui_kit::component::input::Input;
        use gpui_kit::component::{ActiveTheme as _, Disableable, Sizable, h_flex, v_flex};

        let colors = cx.theme().colors;
        #[cfg(not(target_family = "wasm"))]
        let mode = *mode_state.read(cx);
        let dest_input = destination_input.clone();
        #[cfg(not(target_family = "wasm"))]
        let ws_url_for_ui = ws_url_input.clone();
        #[cfg(not(target_family = "wasm"))]
        let ws_token_for_ui = ws_token_input.clone();
        let repo_path_input = path_input.clone();
        let ssh_port_input = port_input.clone();
        let ssh_socket_input = socket_input.clone();
        let ssh_identity_input = identity_input.clone();
        let ssh_alias_input = alias_input.clone();
        let save_to_config = *save_to_config_state.read(cx);
        let show_advanced = *show_advanced_state.read(cx);
        let is_connecting = *connecting_state.read(cx);
        let error_msg = error_state.read(cx).clone();

        let ctx_for_ok = Rc::clone(&connect_ctx);
        let mode_for_ok = mode_state.clone();
        let dest_for_ok = destination_input.clone();
        #[cfg(not(target_family = "wasm"))]
        let ws_url_for_ok = ws_url_input.clone();
        #[cfg(not(target_family = "wasm"))]
        let ws_token_for_ok = ws_token_input.clone();
        #[cfg(not(target_family = "wasm"))]
        let ws_provider_for_ok = ws_provider.clone();
        let path_for_ok = path_input.clone();
        let port_for_ok = port_input.clone();
        let socket_for_ok = socket_input.clone();
        let identity_for_ok = identity_input.clone();
        let alias_for_ok = alias_input.clone();
        let save_for_ok = save_to_config_state.clone();
        let show_advanced_for_ok = show_advanced_state.clone();
        let connecting_for_ok = connecting_state.clone();
        let err_for_ok = error_state.clone();

        let toggle_save = save_to_config_state.clone();
        let toggle_advanced = show_advanced_state.clone();

        let footer = DialogFooter::new()
            .child(DialogClose::new().trigger(|button| {
                button
                    .label(t!("remote_ssh.cancel").to_string())
                    .disabled(is_connecting)
            }))
            .child(
                DialogAction::new().child(
                    Button::new("remote-ssh-connect")
                        .primary()
                        .disabled(is_connecting)
                        .label(if is_connecting {
                            t!("remote_ssh.connecting_action").to_string()
                        } else {
                            t!("remote_ssh.connect_action").to_string()
                        })
                        .on_click(move |_, window, cx| {
                            if *connecting_for_ok.read(cx) {
                                return;
                            }
                            let current_mode = *mode_for_ok.read(cx);
                            let remote_path = path_for_ok.read(cx).value().trim().to_owned();

                            #[cfg(not(target_family = "wasm"))]
                            if current_mode == ConnectMode::WebSocket {
                                let raw_url = ws_url_for_ok.read(cx).value().trim().to_owned();
                                if raw_url.is_empty() || remote_path.is_empty() {
                                    let msg = t!("remote_ssh.ws_validation_error").to_string();
                                    err_for_ok.update(cx, |err, cx| {
                                        *err = Some(msg);
                                        cx.notify();
                                    });
                                    window.refresh();
                                    return;
                                }
                                let endpoint =
                                    match githunk_plugin_remote_client::normalize_ws_endpoint(
                                        &raw_url,
                                    ) {
                                        Ok(url) => url,
                                        Err(err) => {
                                            let msg = err.to_string();
                                            err_for_ok.update(cx, |slot, cx| {
                                                *slot = Some(msg);
                                                cx.notify();
                                            });
                                            window.refresh();
                                            return;
                                        }
                                    };
                                let token_text =
                                    ws_token_for_ok.read(cx).value().trim().to_owned();
                                let token = (!token_text.is_empty()).then_some(token_text);
                                if let Some(ref provider) = ws_provider_for_ok {
                                    provider.set_token(&endpoint, token);
                                }
                                let origin = githunk_core::RepoOrigin::RemoteWeb { endpoint };

                                connecting_for_ok.update(cx, |busy, cx| {
                                    *busy = true;
                                    cx.notify();
                                });
                                err_for_ok.update(cx, |err, cx| {
                                    *err = None;
                                    cx.notify();
                                });
                                window.refresh();

                                let ctx_done = Rc::clone(&ctx_for_ok);
                                let connecting_done = connecting_for_ok.clone();
                                let err_done = err_for_ok.clone();

                                window
                                    .spawn(cx, async move |cx| {
                                        let connect_res =
                                            ctx_done.router.connect(origin.clone()).await;
                                        let _ = cx.update(|window, cx| match connect_res {
                                            Ok(_) => {
                                                connecting_done.update(cx, |busy, cx| {
                                                    *busy = false;
                                                    cx.notify();
                                                });
                                                (ctx_done.open_repository)(
                                                    origin,
                                                    PathBuf::from(remote_path),
                                                    cx,
                                                );
                                                window.close_dialog(cx);
                                            }
                                            Err(err) => {
                                                let msg = err.to_string();
                                                connecting_done.update(cx, |busy, cx| {
                                                    *busy = false;
                                                    cx.notify();
                                                });
                                                err_done.update(cx, |slot, cx| {
                                                    *slot = Some(msg);
                                                    cx.notify();
                                                });
                                                window.refresh();
                                            }
                                        });
                                    })
                                    .detach();
                                return;
                            }

                            let _ = current_mode;
                            let destination = dest_for_ok.read(cx).value().trim().to_owned();
                            if destination.is_empty() || remote_path.is_empty() {
                                let msg = t!("remote_ssh.validation_error").to_string();
                                err_for_ok.update(cx, |err, cx| {
                                    *err = Some(msg);
                                    cx.notify();
                                });
                                window.refresh();
                                return;
                            }
                            let port_text = port_for_ok.read(cx).value().trim().to_owned();
                            let port = if port_text.is_empty() {
                                None
                            } else {
                                match port_text.parse::<u16>().ok().filter(|&p| p > 0) {
                                    Some(port) => Some(port),
                                    None => {
                                        let msg = t!("remote_ssh.invalid_port").to_string();
                                        show_advanced_for_ok.update(cx, |open, cx| {
                                            *open = true;
                                            cx.notify();
                                        });
                                        err_for_ok.update(cx, |err, cx| {
                                            *err = Some(msg);
                                            cx.notify();
                                        });
                                        window.refresh();
                                        return;
                                    }
                                }
                            };
                            let socket_text = socket_for_ok.read(cx).value().trim().to_owned();
                            let remote_socket = (!socket_text.is_empty()).then_some(socket_text);
                            let identity_text =
                                identity_for_ok.read(cx).value().trim().to_owned();
                            let identity_file = (!identity_text.is_empty())
                                .then(|| PathBuf::from(identity_text));

                            let should_save_config = *save_for_ok.read(cx);
                            let alias_text = alias_for_ok.read(cx).value().trim().to_owned();
                            if should_save_config && alias_text.is_empty() {
                                let msg = t!("remote_ssh.alias_required").to_string();
                                err_for_ok.update(cx, |err, cx| {
                                    *err = Some(msg);
                                    cx.notify();
                                });
                                window.refresh();
                                return;
                            }

                            let origin = githunk_core::RepoOrigin::RemoteSsh {
                                destination: destination.clone(),
                                port,
                                remote_binary: None,
                                remote_socket,
                                identity_file: identity_file.clone(),
                            };

                            connecting_for_ok.update(cx, |busy, cx| {
                                *busy = true;
                                cx.notify();
                            });
                            err_for_ok.update(cx, |err, cx| {
                                *err = None;
                                cx.notify();
                            });
                            window.refresh();

                            let ctx_done = Rc::clone(&ctx_for_ok);
                            let connecting_done = connecting_for_ok.clone();
                            let err_done = err_for_ok.clone();

                            window
                                .spawn(cx, async move |cx| {
                                    let connect_res = ctx_done.router.connect(origin.clone()).await;
                                    let _ = cx.update(|window, cx| match connect_res {
                                        Ok(_) => {
                                            #[cfg(not(target_family = "wasm"))]
                                            if should_save_config {
                                                let (user, host_name) =
                                                    match destination.split_once('@') {
                                                        Some((u, h)) => (
                                                            Some(u.to_owned()),
                                                            Some(h.to_owned()),
                                                        ),
                                                        None => (None, Some(destination.clone())),
                                                    };
                                                let entry = githunk_plugin_remote_client::SshConfigHost {
                                                    alias: alias_text.clone(),
                                                    host_name,
                                                    user,
                                                    port,
                                                    identity_file: identity_file.clone(),
                                                    proxy_jump: None,
                                                    source_file: None,
                                                };
                                                if let Err(err) =
                                                    githunk_plugin_remote_client::append_ssh_config_host(
                                                        &entry,
                                                    )
                                                {
                                                    app_log::warn(
                                                        "remote-ssh",
                                                        "save-ssh-config-failed",
                                                        err.to_string(),
                                                    );
                                                }
                                            }
                                            connecting_done.update(cx, |busy, cx| {
                                                *busy = false;
                                                cx.notify();
                                            });
                                            (ctx_done.open_repository)(
                                                origin,
                                                PathBuf::from(remote_path),
                                                cx,
                                            );
                                            window.close_dialog(cx);
                                        }
                                        Err(err) => {
                                            let msg = err.to_string();
                                            connecting_done.update(cx, |busy, cx| {
                                                *busy = false;
                                                cx.notify();
                                            });
                                            err_done.update(cx, |slot, cx| {
                                                *slot = Some(msg);
                                                cx.notify();
                                            });
                                            window.refresh();
                                        }
                                    });
                                })
                                .detach();
                        }),
                ),
            );

        #[cfg(not(target_family = "wasm"))]
        let mode_switcher = {
            let mode_to_ssh = mode_state.clone();
            let err_to_ssh = error_state.clone();
            let dest_focus = destination_input.clone();
            let mode_to_ws = mode_state.clone();
            let err_to_ws = error_state.clone();
            let ws_focus = ws_url_input.clone();
            let mut ssh_btn = Button::new("remote-mode-ssh")
                .xsmall()
                .disabled(is_connecting)
                .label(t!("remote_ssh.mode_ssh").to_string())
                .aria_selected(mode == ConnectMode::Ssh)
                .on_click(move |_, window, cx| {
                    mode_to_ssh.update(cx, |m, cx| {
                        *m = ConnectMode::Ssh;
                        cx.notify();
                    });
                    err_to_ssh.update(cx, |e, cx| {
                        *e = None;
                        cx.notify();
                    });
                    dest_focus.update(cx, |s, cx| s.focus(window, cx));
                    window.refresh();
                });
            if mode == ConnectMode::Ssh {
                ssh_btn = ssh_btn.primary();
            } else {
                ssh_btn = ssh_btn.outline();
            }
            let mut ws_btn = Button::new("remote-mode-wss")
                .xsmall()
                .disabled(is_connecting)
                .label(t!("remote_ssh.mode_wss").to_string())
                .aria_selected(mode == ConnectMode::WebSocket)
                .on_click(move |_, window, cx| {
                    mode_to_ws.update(cx, |m, cx| {
                        *m = ConnectMode::WebSocket;
                        cx.notify();
                    });
                    err_to_ws.update(cx, |e, cx| {
                        *e = None;
                        cx.notify();
                    });
                    ws_focus.update(cx, |s, cx| s.focus(window, cx));
                    window.refresh();
                });
            if mode == ConnectMode::WebSocket {
                ws_btn = ws_btn.primary();
            } else {
                ws_btn = ws_btn.outline();
            }
            Some(h_flex().gap_1p5().child(ssh_btn).child(ws_btn))
        };
        #[cfg(target_family = "wasm")]
        let mode_switcher: Option<gpui_kit::Div> = None;

        #[cfg(not(target_family = "wasm"))]
        let is_ws_mode = mode == ConnectMode::WebSocket;
        #[cfg(target_family = "wasm")]
        let is_ws_mode = false;

        let connected_section = (!is_ws_mode && !connected_ssh_origins.is_empty()).then(|| {
            let mut chips = h_flex().flex_wrap().gap_1p5();
            for (idx, origin) in connected_ssh_origins.iter().enumerate() {
                let githunk_core::RepoOrigin::RemoteSsh {
                    destination,
                    port,
                    remote_socket,
                    identity_file,
                    ..
                } = origin
                else {
                    continue;
                };
                let label = origin
                    .short_badge_label()
                    .unwrap_or_else(|| origin.connection_key());
                let dest_val = destination.clone();
                let port_val = port.map(|p| p.to_string()).unwrap_or_default();
                let sock_val = remote_socket.clone().unwrap_or_default();
                let id_val = identity_file
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let d_in = destination_input.clone();
                let p_in = port_input.clone();
                let s_in = socket_input.clone();
                let i_in = identity_input.clone();
                let path_in = path_input.clone();
                chips = chips.child(
                    Button::new(SharedString::from(format!("ssh-connected-chip:{idx}")))
                        .xsmall()
                        .outline()
                        .disabled(is_connecting)
                        .accessibility_label(label.clone())
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .child(div().size(px(6.0)).rounded_full().bg(colors.success))
                                .child(label),
                        )
                        .on_click(move |_, window, cx| {
                            d_in.update(cx, |s, cx| s.set_value(dest_val.clone(), window, cx));
                            p_in.update(cx, |s, cx| s.set_value(port_val.clone(), window, cx));
                            s_in.update(cx, |s, cx| s.set_value(sock_val.clone(), window, cx));
                            i_in.update(cx, |s, cx| s.set_value(id_val.clone(), window, cx));
                            path_in.update(cx, |s, cx| s.focus(window, cx));
                        }),
                );
            }
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(colors.muted_foreground)
                        .child(t!("remote_ssh.connected_hosts_label").to_string()),
                )
                .child(chips)
        });

        #[cfg(not(target_family = "wasm"))]
        let connected_ws_section = (is_ws_mode && !connected_web_origins.is_empty()).then(|| {
            let mut chips = h_flex().flex_wrap().gap_1p5();
            for (idx, origin) in connected_web_origins.iter().enumerate() {
                let githunk_core::RepoOrigin::RemoteWeb { endpoint } = origin else {
                    continue;
                };
                let label = origin
                    .short_badge_label()
                    .unwrap_or_else(|| origin.connection_key());
                let url_val = endpoint.clone();
                let u_in = ws_url_input.clone();
                let path_in = path_input.clone();
                chips = chips.child(
                    Button::new(SharedString::from(format!("ws-connected-chip:{idx}")))
                        .xsmall()
                        .outline()
                        .disabled(is_connecting)
                        .accessibility_label(label.clone())
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .child(div().size(px(6.0)).rounded_full().bg(colors.success))
                                .child(label),
                        )
                        .on_click(move |_, window, cx| {
                            u_in.update(cx, |s, cx| s.set_value(url_val.clone(), window, cx));
                            path_in.update(cx, |s, cx| s.focus(window, cx));
                        }),
                );
            }
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(colors.muted_foreground)
                        .child(t!("remote_ssh.ws_connected_servers_label").to_string()),
                )
                .child(chips)
        });
        #[cfg(target_family = "wasm")]
        let connected_ws_section: Option<gpui_kit::Div> = None;

        #[cfg(not(target_family = "wasm"))]
        let ssh_config_section = (!is_ws_mode).then(|| {
            let loaded_hosts = ssh_config_hosts_state.read(cx).clone();
            let content: gpui_kit::AnyElement = match loaded_hosts {
                None => div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(t!("remote_ssh.ssh_config_loading").to_string())
                    .into_any_element(),
                Some(hosts) if hosts.is_empty() => div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(t!("remote_ssh.ssh_config_empty").to_string())
                    .into_any_element(),
                Some(hosts) => {
                    let mut chips = h_flex().flex_wrap().gap_1p5();
                    for (idx, host) in hosts.into_iter().take(16).enumerate() {
                        let alias = host.alias.clone();
                        let subtitle = host.display_subtitle();
                        let label = match subtitle {
                            Some(sub) => format!("{alias} ({sub})"),
                            None => alias.clone(),
                        };
                        let d_in = destination_input.clone();
                        let p_in = port_input.clone();
                        let i_in = identity_input.clone();
                        let path_in = path_input.clone();
                        chips = chips.child(
                            Button::new(SharedString::from(format!("ssh-config-host:{idx}")))
                                .xsmall()
                                .outline()
                                .disabled(is_connecting)
                                .icon(Icon::new(IconName::Globe))
                                .label(label)
                                .on_click(move |_, window, cx| {
                                    d_in.update(cx, |s, cx| s.set_value(alias.clone(), window, cx));
                                    p_in.update(cx, |s, cx| s.set_value("", window, cx));
                                    i_in.update(cx, |s, cx| s.set_value("", window, cx));
                                    path_in.update(cx, |s, cx| s.focus(window, cx));
                                }),
                        );
                    }
                    chips.into_any_element()
                }
            };
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(colors.muted_foreground)
                        .child(t!("remote_ssh.ssh_config_label").to_string()),
                )
                .child(content)
        });
        #[cfg(target_family = "wasm")]
        let ssh_config_section: Option<gpui_kit::Div> = None;

        #[cfg(not(target_family = "wasm"))]
        let ws_form_fields = is_ws_mode.then(|| {
            v_flex()
                .gap_3()
                .child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(t!("remote_ssh.ws_url_label").to_string()),
                        )
                        .child(
                            Input::new(&ws_url_for_ui)
                                .aria_label(t!("remote_ssh.ws_url_label").to_string()),
                        ),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(t!("remote_ssh.ws_token_label").to_string()),
                        )
                        .child(
                            Input::new(&ws_token_for_ui)
                                .aria_label(t!("remote_ssh.ws_token_label").to_string()),
                        ),
                )
        });
        #[cfg(target_family = "wasm")]
        let ws_form_fields: Option<gpui_kit::Div> = None;

        dialog
            .title(t!("remote_ssh.dialog_title").to_string())
            .w(px(520.0))
            .child(
                v_flex()
                    .gap_3()
                    .when_some(mode_switcher, |col, switcher| col.child(switcher))
                    .when_some(connected_section, |col, sec| col.child(sec))
                    .when_some(connected_ws_section, |col, sec| col.child(sec))
                    .when_some(ssh_config_section, |col, sec| col.child(sec))
                    .when_some(ws_form_fields, |col, sec| col.child(sec))
                    .when(!is_ws_mode, |col| {
                        col.child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(t!("remote_ssh.destination_label").to_string()),
                                )
                                .child(
                                    Input::new(&dest_input)
                                        .aria_label(t!("remote_ssh.destination_label").to_string()),
                                ),
                        )
                    })
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(t!("remote_ssh.path_label").to_string()),
                            )
                            .child(
                                Input::new(&repo_path_input)
                                    .aria_label(t!("remote_ssh.path_label").to_string()),
                            ),
                    )
                    .when(!is_ws_mode && !cfg!(target_family = "wasm"), |col| {
                        col.child(
                            v_flex()
                                .gap_1p5()
                                .child(
                                    Checkbox::new("remote-ssh-save-config")
                                        .checked(save_to_config)
                                        .label(t!("remote_ssh.save_to_config").to_string())
                                        .on_click(move |checked, window, cx| {
                                            toggle_save.update(cx, |slot, cx| {
                                                *slot = *checked;
                                                cx.notify();
                                            });
                                            window.refresh();
                                        }),
                                )
                                .when(save_to_config, |inner| {
                                    inner.child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .child(t!("remote_ssh.alias_label").to_string()),
                                            )
                                            .child(
                                                Input::new(&ssh_alias_input)
                                                    .aria_label(t!("remote_ssh.alias_label").to_string()),
                                            ),
                                    )
                                }),
                        )
                    })
                    .when(!is_ws_mode, |col| {
                        let advanced_label = t!("remote_ssh.advanced_options").to_string();
                        col.child(
                            h_flex()
                                .id("remote-ssh-advanced-toggle")
                                .aria_label(advanced_label.clone())
                                .aria_expanded(show_advanced)
                                .items_center()
                                .gap_1()
                                .pt_1()
                                .rounded_sm()
                                .border_1()
                                .border_color(gpui_kit::transparent_black())
                                .cursor_pointer()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .hover(|s| s.text_color(colors.foreground))
                                .focus_visible(|s| s.border_color(colors.ring))
                                .on_click(move |_, window, cx| {
                                    toggle_advanced.update(cx, |open, cx| {
                                        *open = !*open;
                                        cx.notify();
                                    });
                                    window.refresh();
                                })
                                .child(
                                    Icon::new(if show_advanced {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .size(px(12.0)),
                                )
                                .child(t!("remote_ssh.advanced_options").to_string()),
                        )
                    })
                    .when(!is_ws_mode && show_advanced, |col| {
                        col.child(
                            v_flex()
                                .gap_2p5()
                                .pl_3()
                                .border_l_1()
                                .border_color(colors.border.opacity(0.6))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            v_flex()
                                                .w(px(120.0))
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(colors.muted_foreground)
                                                        .child(
                                                            t!("remote_ssh.port_label").to_string(),
                                                        ),
                                                )
                                                .child(
                                                    Input::new(&ssh_port_input)
                                                        .aria_label(t!("remote_ssh.port_label").to_string()),
                                                ),
                                        )
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(colors.muted_foreground)
                                                        .child(
                                                            t!("remote_ssh.socket_label")
                                                                .to_string(),
                                                        ),
                                                )
                                                .child(
                                                    Input::new(&ssh_socket_input)
                                                        .aria_label(t!("remote_ssh.socket_label").to_string()),
                                                ),
                                        ),
                                )
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(colors.muted_foreground)
                                                .child(
                                                    t!("remote_ssh.identity_label").to_string(),
                                                ),
                                        )
                                        .child(
                                            Input::new(&ssh_identity_input)
                                                .aria_label(t!("remote_ssh.identity_label").to_string()),
                                        ),
                                ),
                        )
                    })
                    .when_some(error_msg, |col, msg| {
                        let hint = if is_ws_mode {
                            t!("remote_ssh.ws_connect_hint").to_string()
                        } else {
                            t!("remote_ssh.connect_hint").to_string()
                        };
                        col.child(
                            v_flex()
                                .gap_1()
                                .p_2()
                                .rounded_md()
                                .bg(colors.danger.opacity(0.08))
                                .border_1()
                                .border_color(colors.danger.opacity(0.35))
                                .child(div().text_xs().text_color(colors.danger).child(msg))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(colors.muted_foreground)
                                        .child(hint),
                                ),
                        )
                    }),
            )
            .footer(footer)
    });
}
