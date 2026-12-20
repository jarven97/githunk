#[cfg(not(target_family = "wasm"))]
pub mod ssh_backend;

use std::path::PathBuf;
use std::rc::Rc;

use githunk_backend::{AsyncDeliveryRunner, OriginBackendProvider};
use githunk_logger::app_log;
use githunk_plugin_api::{
    CommandMarker, CommandSpec, PluginContext, PluginError, PluginReadContext, PluginRegistrar,
    UiItemContribution, UiSlot, WorkbenchPlugin,
};
use githunk_plugin_remote_api::{RemoteRegistry, RemoteSessionProvider, RemoteTransportProvider};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, SharedString, Window, div, px};

pub use githunk_plugin_remote_api::RemoteSessionKey;
#[cfg(not(target_family = "wasm"))]
pub use ssh_backend::{SshConnectorFn, SshOnCloseFn, SshOriginBackendProvider};

rust_i18n::i18n!("locales", fallback = "en");

use rust_i18n::t;

/// Unified alias for [`SshRemotePlugin`] backed by [`RemoteRegistry`].
pub type RemotePlugin = SshRemotePlugin;

/// Pluggable Remote plugin implementing [`WorkbenchPlugin`], aggregating
/// [`RemoteTransportProvider`] backends in [`RemoteRegistry`], and
/// self-registering [`RemoteSessionKey`] during [`WorkbenchPlugin::on_mount`].
pub struct SshRemotePlugin {
    registry: RemoteRegistry,
}

impl Default for SshRemotePlugin {
    fn default() -> Self {
        Self::new(None)
    }
}

pub struct RemoteSshConnectCommand;
impl CommandMarker for RemoteSshConnectCommand {
    const ID: &'static str = "remote_ssh.connect";
}

impl SshRemotePlugin {
    pub const ID: &'static str = "githunk.remote_ssh";
    pub const CMD_CONNECT: &'static str = RemoteSshConnectCommand::ID;

    pub fn new(delivery_runner: Option<AsyncDeliveryRunner>) -> Self {
        let registry = RemoteRegistry::new();
        #[cfg(not(target_family = "wasm"))]
        {
            registry.register(Rc::new(SshOriginBackendProvider::new(delivery_runner)));
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = delivery_runner;
        }
        Self { registry }
    }

    /// Creates an empty remote plugin with no pre-registered transports.
    pub fn empty() -> Self {
        Self {
            registry: RemoteRegistry::new(),
        }
    }

    /// Registers an additional [`RemoteTransportProvider`] (e.g. WebSocket,
    /// WSL, Docker) into this plugin's [`RemoteRegistry`].
    pub fn with_transport(self, provider: Rc<dyn RemoteTransportProvider>) -> Self {
        self.registry.register(provider);
        self
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn with_connector(connector: SshConnectorFn) -> Self {
        Self {
            registry: RemoteRegistry::new()
                .with_provider(Rc::new(SshOriginBackendProvider::with_connector(connector))),
        }
    }

    /// Returns a strongly-typed [`RemoteSessionProvider`] handle registered
    /// into [`githunk_plugin_api::ServiceRegistry`] via [`RemoteSessionKey`].
    pub fn session_service(&self) -> Rc<dyn RemoteSessionProvider> {
        Rc::new(self.registry.clone())
    }
}

impl WorkbenchPlugin for SshRemotePlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        t!("remote_ssh.display_name").to_string()
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.provide_service::<RemoteSessionKey>(self.session_service());
        Ok(())
    }

    fn origin_backend(&self) -> Option<Rc<dyn OriginBackendProvider>> {
        if self.registry.is_empty() {
            None
        } else {
            Some(Rc::new(self.registry.clone()) as Rc<dyn OriginBackendProvider>)
        }
    }

    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        vec![
            CommandSpec::for_marker::<RemoteSshConnectCommand>(
                t!("remote_ssh.category").to_string(),
                t!("remote_ssh.connect").to_string(),
                AssetIconName::Globe,
            )
            .with_keywords(vec![
                "remote".into(),
                "ssh".into(),
                "connect".into(),
                "远端".into(),
                "连接".into(),
            ]),
        ]
    }

    fn ui_items(&self, slot: UiSlot, _ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
        if slot == UiSlot::HubOpenRepoDropdown {
            vec![UiItemContribution::new(
                Self::CMD_CONNECT,
                t!("remote_ssh.display_name").to_string(),
                AssetIconName::Globe,
            )]
        } else {
            Vec::new()
        }
    }

    fn execute_command(
        &self,
        command_id: &str,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if command_id != Self::CMD_CONNECT {
            return false;
        }
        open_connect_dialog(ctx, window, cx);
        true
    }
}

fn open_connect_dialog(ctx: PluginContext, window: &mut Window, cx: &mut App) {
    let connect_ctx = Rc::new(ctx);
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
    let ssh_config_hosts_state: Entity<Option<Vec<githunk_plugin_remote_client::SshConfigHost>>> =
        cx.new(|_| None);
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
                                            (ctx_done.notify)(cx);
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
                                                    .child(t!("remote_ssh.alias_label").to_string()),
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
                                                            t!("remote_ssh.port_label").to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    struct TestHost;

    impl githunk_platform::AppHost for TestHost {
        fn capabilities(&self) -> githunk_platform::HostCapabilities {
            githunk_platform::HostCapabilities::desktop()
        }
    }

    #[test]
    fn ssh_plugin_exposes_metadata_commands_and_hub_action() {
        rust_i18n::set_locale("en");
        let plugin = SshRemotePlugin::new(None);
        assert_eq!(plugin.id(), SshRemotePlugin::ID);
        assert!(!plugin.display_name().trim().is_empty());
        assert!(plugin.origin_backend().is_some());

        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(TestHost);
        let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
            githunk_backend::CompositeBackendRouter::new(githunk_git_types::RepoOrigin::Local),
        );
        let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
        let settings = Rc::new(githunk_plugin_api::PluginSettingsStore::default());
        let ctx = PluginReadContext {
            active_repo: None,
            host: &host,
            router: &router,
            services: &services,
            settings: &settings,
        };
        let cmds = plugin.commands(&ctx);
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].id, SshRemotePlugin::CMD_CONNECT);
        assert_eq!(cmds[0].category, "Repo");
        assert!(cmds[0].keywords.iter().any(|k| k == "ssh"));

        rust_i18n::set_locale("zh-CN");
        assert_eq!(plugin.display_name(), "远程 SSH");
        assert_eq!(plugin.commands(&ctx)[0].category, "仓库");
        rust_i18n::set_locale("en");

        let hub_items = plugin.ui_items(UiSlot::HubOpenRepoDropdown, &ctx);
        assert_eq!(hub_items.len(), 1);
        assert_eq!(hub_items[0].id, SshRemotePlugin::CMD_CONNECT);

        assert!(services.get::<RemoteSessionKey>().is_none());
        services.provide::<RemoteSessionKey>(plugin.session_service());
        let session_svc = services
            .get::<RemoteSessionKey>()
            .expect("RemoteSessionKey should resolve once registered");
        assert_eq!(session_svc.transport_names(), vec!["Remote SSH".to_owned()]);
    }
}
