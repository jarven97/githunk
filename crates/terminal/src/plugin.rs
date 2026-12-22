//! Microkernel [`WorkbenchPlugin`] adapter for the cross-platform integrated
//! terminal module.
//!
//! Host applications (`apps/desktop`, `apps/web`) inject their platform
//! [`TerminalBackendFactory`] via [`TerminalPlugin::with_backend_factory`],
//! which `TerminalPlugin::on_mount` registers under [`TerminalBackendKey`] in
//! `ServiceRegistry`.

use std::rc::Rc;

use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, CommandMarker, CommandSpec, KeybindingContext,
    KeybindingSpec, LocalizedText, PluginError, PluginManifest, PluginShortcutSpec,
    WorkbenchPlugin,
};
use gpui_kit::App;
use gpui_kit::assets::IconName;

use crate::backend::{TerminalBackendFactory, TerminalBackendKey};

pub struct TerminalToggleCommand;
impl CommandMarker for TerminalToggleCommand {
    const ID: &'static str = "terminal.toggle";
}

pub struct TerminalNewSessionCommand;
impl CommandMarker for TerminalNewSessionCommand {
    const ID: &'static str = "terminal.new_session";
}

/// Built-in [`WorkbenchPlugin`] for the integrated terminal panel.
#[derive(Default)]
pub struct TerminalPlugin {
    backend_factory: Option<Rc<dyn TerminalBackendFactory>>,
}

impl TerminalPlugin {
    pub const ID: &'static str = "terminal";

    pub fn new() -> Self {
        Self {
            backend_factory: None,
        }
    }

    /// Configures the host-provided [`TerminalBackendFactory`] registered under
    /// [`TerminalBackendKey`] when this plugin mounts.
    pub fn with_backend_factory(mut self, factory: Rc<dyn TerminalBackendFactory>) -> Self {
        self.backend_factory = Some(factory);
        self
    }
}

impl WorkbenchPlugin for TerminalPlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Integrated Terminal".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Integrated Terminal",
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
            toggleable: true,
        }
    }

    fn set_locale(&self, locale: &str) {
        crate::set_locale(locale);
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        if let Some(factory) = &self.backend_factory {
            registrar.provide_service::<TerminalBackendKey>(Rc::clone(factory));
        }
        let toggle_kb = KeybindingSpec::new("ctrl-`", KeybindingContext::Global);
        registrar.register_command_with_handler(
            CommandSpec::for_marker::<TerminalToggleCommand>(
                "Terminal",
                "Toggle Integrated Terminal",
                IconName::SquareTerminal,
            )
            .with_default_keybinding(toggle_kb.clone())
            .with_keywords(vec![
                "terminal".into(),
                "shell".into(),
                "pty".into(),
                "终端".into(),
            ]),
            Rc::new(|ctx, _window, cx| {
                ctx.nav.toggle_terminal(cx);
            }),
        );
        registrar.register_command_with_handler(
            CommandSpec::for_marker::<TerminalNewSessionCommand>(
                "Terminal",
                "New Terminal Session",
                IconName::Plus,
            )
            .with_keywords(vec![
                "terminal".into(),
                "new".into(),
                "session".into(),
                "新建终端".into(),
            ]),
            Rc::new(|ctx, _window, cx| {
                ctx.nav.new_terminal_session(cx);
            }),
        );
        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<TerminalToggleCommand>(
                Self::ID,
                LocalizedText::bilingual("Terminal", "终端"),
                LocalizedText::bilingual("Toggle Integrated Terminal", "切换集成终端"),
            )
            .with_default_keybinding(toggle_kb),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_plugin_declares_lazy_view_activation() {
        let plugin = TerminalPlugin::new();
        assert_eq!(plugin.id(), TerminalPlugin::ID);
        assert_eq!(plugin.manifest().activation, ActivationPolicy::Startup);
        assert!(plugin.manifest().toggleable);
    }
}
