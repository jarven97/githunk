#[cfg(not(target_family = "wasm"))]
pub mod ssh_backend;
#[cfg(not(target_family = "wasm"))]
pub mod ws_backend;

use std::rc::Rc;

use githunk_backend::{AsyncDeliveryRunner, OriginBackendProvider};
use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, CommandMarker, CommandProvider, CommandSpec,
    PluginContext, PluginError, PluginManifest, PluginReadContext, UiItemContribution, UiSlot,
    WorkbenchPlugin,
};
use githunk_plugin_remote_api::{RemoteRegistry, RemoteSessionProvider, RemoteTransportProvider};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::prelude::*;
use gpui_kit::{App, Window};

pub use githunk_plugin_remote_api::RemoteSessionKey;
#[cfg(not(target_family = "wasm"))]
pub use ssh_backend::{SshConnectorFn, SshOnCloseFn, SshOriginBackendProvider};
#[cfg(not(target_family = "wasm"))]
pub use ws_backend::{WebSocketOriginBackendProvider, WsConnectorFn};

rust_i18n::i18n!("locales", fallback = "en");

use rust_i18n::t;

/// Backwards-compatible alias for [`RemotePlugin`].
pub type SshRemotePlugin = RemotePlugin;

/// Pluggable Remote plugin implementing [`WorkbenchPlugin`], aggregating
/// [`RemoteTransportProvider`] backends in [`RemoteRegistry`], and
/// self-registering [`RemoteSessionKey`] during [`WorkbenchPlugin::on_mount`].
pub struct RemotePlugin {
    registry: RemoteRegistry,
    #[cfg(not(target_family = "wasm"))]
    ws_provider: Option<Rc<WebSocketOriginBackendProvider>>,
}

impl Default for RemotePlugin {
    fn default() -> Self {
        Self::new(None)
    }
}

pub struct RemoteSshConnectCommand;
impl CommandMarker for RemoteSshConnectCommand {
    const ID: &'static str = "remote_ssh.connect";
}

impl RemotePlugin {
    pub const ID: &'static str = "remote_ssh";
    pub const CMD_CONNECT: &'static str = RemoteSshConnectCommand::ID;

    pub fn new(delivery_runner: Option<AsyncDeliveryRunner>) -> Self {
        let registry = RemoteRegistry::new();
        #[cfg(not(target_family = "wasm"))]
        let ws_provider = {
            registry.register(Rc::new(SshOriginBackendProvider::new(
                delivery_runner.clone(),
            )));
            let ws = Rc::new(WebSocketOriginBackendProvider::new(delivery_runner));
            registry.register(Rc::clone(&ws) as Rc<dyn RemoteTransportProvider>);
            Some(ws)
        };
        #[cfg(target_family = "wasm")]
        {
            let _ = delivery_runner;
        }
        Self {
            registry,
            #[cfg(not(target_family = "wasm"))]
            ws_provider,
        }
    }

    /// Creates an empty remote plugin with no pre-registered transports.
    pub fn empty() -> Self {
        Self {
            registry: RemoteRegistry::new(),
            #[cfg(not(target_family = "wasm"))]
            ws_provider: None,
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
            ws_provider: None,
        }
    }

    /// Returns a strongly-typed [`RemoteSessionProvider`] handle registered
    /// into [`githunk_plugin_api::ServiceRegistry`] via [`RemoteSessionKey`].
    pub fn session_service(&self) -> Rc<dyn RemoteSessionProvider> {
        Rc::new(self.registry.clone())
    }
}

struct RemoteOriginExtension {
    registry: RemoteRegistry,
}

struct RemoteCommandProvider {
    #[cfg(not(target_family = "wasm"))]
    ws_provider: Option<Rc<WebSocketOriginBackendProvider>>,
}

impl CommandProvider for RemoteCommandProvider {
    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        SshRemotePlugin::build_commands()
    }

    fn execute(
        &self,
        command_id: &str,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if command_id != SshRemotePlugin::CMD_CONNECT {
            return false;
        }
        #[cfg(not(target_family = "wasm"))]
        open_connect_dialog(ctx, self.ws_provider.clone(), window, cx);
        #[cfg(target_family = "wasm")]
        open_connect_dialog(ctx, window, cx);
        true
    }
}

impl githunk_plugin_api::OriginExtension for RemoteOriginExtension {
    fn origin_backend(&self) -> Option<Rc<dyn OriginBackendProvider>> {
        if self.registry.is_empty() {
            None
        } else {
            Some(Rc::new(self.registry.clone()) as Rc<dyn OriginBackendProvider>)
        }
    }
}

impl WorkbenchPlugin for SshRemotePlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        t!("remote_ssh.display_name").to_string()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Remote (SSH / WebSocket)",
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
            toggleable: true,
        }
    }

    fn on_mount(
        &self,
        registrar: &mut githunk_plugin_api::PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.register_origin_extension(Rc::new(RemoteOriginExtension {
            registry: self.registry.clone(),
        }));
        Ok(())
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.provide_service::<RemoteSessionKey>(self.session_service());
        registrar.register_command_provider(Rc::new(RemoteCommandProvider {
            #[cfg(not(target_family = "wasm"))]
            ws_provider: self.ws_provider.clone(),
        }));
        Ok(())
    }

    fn set_locale(&self, locale: &str) {
        rust_i18n::set_locale(locale);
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
}

impl SshRemotePlugin {
    pub(crate) fn build_commands() -> Vec<CommandSpec> {
        vec![
            CommandSpec::for_marker::<RemoteSshConnectCommand>(
                t!("remote_ssh.category").to_string(),
                t!("remote_ssh.connect").to_string(),
                AssetIconName::Globe,
            )
            .with_keywords(vec![
                "remote".into(),
                "ssh".into(),
                "https".into(),
                "wss".into(),
                "web".into(),
                "server".into(),
                "connect".into(),
                "远端".into(),
                "连接".into(),
            ]),
        ]
    }
}

mod connect_dialog;
#[cfg(all(test, not(target_family = "wasm")))]
mod connect_dialog_tests;
use connect_dialog::open_connect_dialog;

#[cfg(test)]
mod tests;
