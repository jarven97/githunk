use std::path::PathBuf;
use std::rc::Rc;

use githunk_logger::app_log;
use githunk_workbench::{RepoSourceConnectContext, RepoSourceProvider};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, SharedString, Window, div, px};

rust_i18n::i18n!("../ui/locales", fallback = "en");

use rust_i18n::t;

/// Pluggable Remote-SSH repository source registered by host applications onto
/// [`githunk_workbench::AppShell`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SshRepoSourceProvider;

impl SshRepoSourceProvider {
    pub const ID: &'static str = "remote-ssh";

    pub const fn new() -> Self {
        Self
    }
}

impl RepoSourceProvider for SshRepoSourceProvider {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn hub_label(&self) -> String {
        t!("hub.remote_ssh").to_string()
    }

    fn command_palette_label(&self) -> String {
        t!("remote_ssh.connect").to_string()
    }

    fn command_palette_keywords(&self) -> &'static [&'static str] {
        &["remote", "ssh", "connect", "远端", "连接"]
    }

    fn open_connect_dialog(
        &self,
        connect_ctx: RepoSourceConnectContext,
        window: &mut Window,
        cx: &mut App,
    ) {
        let connect_ctx = Rc::new(connect_ctx);
        let connected_ssh_origins: Vec<githunk_git_types::RepoOrigin> = connect_ctx
            .router
            .connected_origins()
            .into_iter()
            .filter(|origin| origin.is_ssh())
            .collect();

        let destination_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("remote_ssh.destination_placeholder").to_string())
        });
        let path_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("remote_ssh.path_placeholder").to_string())
        });
        let port_input = cx.new(|cx| InputState::new(window, cx).placeholder("22"));
        let socket_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("remote_ssh.socket_placeholder").to_string())
        });
        let identity_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("remote_ssh.identity_placeholder").to_string())
        });
        let alias_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("remote_ssh.alias_placeholder").to_string())
        });
        let save_to_config_state: Entity<bool> = cx.new(|_| false);
        let show_advanced_state: Entity<bool> = cx.new(|_| false);
        let connecting_state: Entity<bool> = cx.new(|_| false);
        let error_state: Entity<Option<String>> = cx.new(|_| None);

        #[cfg(not(target_family = "wasm"))]
        let ssh_config_hosts_state: Entity<Option<Vec<githunk_remote_client::SshConfigHost>>> =
            cx.new(|_| None);
        #[cfg(not(target_family = "wasm"))]
        {
            let hosts_entity = ssh_config_hosts_state.clone();
            window
                .spawn(cx, async move |cx| {
                    let hosts = cx
                        .background_executor()
                        .spawn(async { githunk_remote_client::load_ssh_config_hosts() })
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

        destination_input.update(cx, |state, cx| state.focus(window, cx));

        window.open_dialog(cx, move |dialog, _, cx| {
            use gpui_kit::assets::IconName;
            use gpui_kit::base::StyledExt as _;
            use gpui_kit::component::Icon;
            use gpui_kit::component::checkbox::Checkbox;
            use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
            use gpui_kit::component::input::Input;
            use gpui_kit::component::{ActiveTheme as _, Disableable, Sizable, h_flex, v_flex};

            let colors = cx.theme().colors;
            let dest_input = destination_input.clone();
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
            let dest_for_ok = destination_input.clone();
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
                        .label(t!("common.cancel").to_string())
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
                                let destination = dest_for_ok.read(cx).value().trim().to_owned();
                                let remote_path = path_for_ok.read(cx).value().trim().to_owned();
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
                                let remote_socket =
                                    (!socket_text.is_empty()).then_some(socket_text);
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

                                let origin = githunk_git_types::RepoOrigin::RemoteSsh {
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
                                        let connect_res =
                                            ctx_done.router.connect(origin.clone()).await;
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
                                                            None => {
                                                                (None, Some(destination.clone()))
                                                            }
                                                        };
                                                    let entry =
                                                        githunk_remote_client::SshConfigHost {
                                                            alias: alias_text.clone(),
                                                            host_name,
                                                            user,
                                                            port,
                                                            identity_file: identity_file.clone(),
                                                            proxy_jump: None,
                                                            source_file: None,
                                                        };
                                                    if let Err(err) =
                                                        githunk_remote_client::append_ssh_config_host(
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
                                                ctx_done.open_folder(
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
                                                ctx_done.sync_connection_badge(cx);
                                                window.refresh();
                                            }
                                        });
                                    })
                                    .detach();
                            }),
                    ),
                );

            let connected_section = (!connected_ssh_origins.is_empty()).then(|| {
                let mut chips = h_flex().flex_wrap().gap_1p5();
                for (idx, origin) in connected_ssh_origins.iter().enumerate() {
                    let githunk_git_types::RepoOrigin::RemoteSsh {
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
                        .unwrap_or_else(|| destination.clone());
                    let dest_val = destination.clone();
                    let port_val = port.map(|p| p.to_string()).unwrap_or_default();
                    let sock_val = remote_socket.clone().unwrap_or_default();
                    let id_val = identity_file
                        .as_ref()
                        .map(|p| p.display().to_string())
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
            let ssh_config_section = {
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
                                        d_in.update(cx, |s, cx| {
                                            s.set_value(alias.clone(), window, cx)
                                        });
                                        // Clear explicit port/identity so OpenSSH resolves
                                        // the Host block directly from ~/.ssh/config.
                                        p_in.update(cx, |s, cx| s.set_value("", window, cx));
                                        i_in.update(cx, |s, cx| s.set_value("", window, cx));
                                        path_in.update(cx, |s, cx| s.focus(window, cx));
                                    }),
                            );
                        }
                        chips.into_any_element()
                    }
                };
                Some(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(colors.muted_foreground)
                                .child(t!("remote_ssh.ssh_config_label").to_string()),
                        )
                        .child(content),
                )
            };
            #[cfg(target_family = "wasm")]
            let ssh_config_section: Option<gpui_kit::Div> = None;

            dialog
                .title(t!("remote_ssh.dialog_title").to_string())
                .w(px(520.0))
                .child(
                    v_flex()
                        .gap_3()
                        .when_some(connected_section, |col, sec| col.child(sec))
                        .when_some(ssh_config_section, |col, sec| col.child(sec))
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(t!("remote_ssh.destination_label").to_string()),
                                )
                                .child(Input::new(&dest_input)),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(t!("remote_ssh.path_label").to_string()),
                                )
                                .child(Input::new(&repo_path_input)),
                        )
                        .when(!cfg!(target_family = "wasm"), |col| {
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
                                                        .child(
                                                            t!("remote_ssh.alias_label")
                                                                .to_string(),
                                                        ),
                                                )
                                                .child(Input::new(&ssh_alias_input)),
                                        )
                                    }),
                            )
                        })
                        .child(
                            h_flex()
                                .id("remote-ssh-advanced-toggle")
                                .items_center()
                                .gap_1()
                                .pt_1()
                                .cursor_pointer()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .hover(|s| s.text_color(colors.foreground))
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
                        .when(show_advanced, |col| {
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
                                                                t!("remote_ssh.port_label")
                                                                    .to_string(),
                                                            ),
                                                    )
                                                    .child(Input::new(&ssh_port_input)),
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
                                                    .child(Input::new(&ssh_socket_input)),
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
                                            .child(Input::new(&ssh_identity_input)),
                                    ),
                            )
                        })
                        .when_some(error_msg, |col, msg| {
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
                                            .child(t!("remote_ssh.connect_hint").to_string()),
                                    ),
                            )
                        }),
                )
                .footer(footer)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_provider_exposes_stable_metadata() {
        rust_i18n::set_locale("en");
        let provider = SshRepoSourceProvider::new();
        assert_eq!(provider.id(), SshRepoSourceProvider::ID);
        assert!(!provider.hub_label().trim().is_empty());
        assert!(!provider.command_palette_label().trim().is_empty());
        assert!(provider.command_palette_keywords().contains(&"ssh"));
    }
}
