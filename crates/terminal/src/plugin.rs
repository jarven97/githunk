//! Microkernel [`WorkbenchPlugin`] adapter for the cross-platform integrated
//! terminal module.
//!
//! Host applications (`apps/desktop`, `apps/web`) inject their platform
//! [`TerminalBackendFactory`] via [`TerminalPlugin::with_backend_factory`],
//! which `TerminalPlugin::on_activate` registers under [`TerminalBackendKey`] in
//! `ServiceRegistry`.

use std::cell::RefCell;
use std::rc::Rc;

use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, CommandMarker, CommandProvider, CommandSpec,
    KeybindingContext, KeybindingSpec, LocalizedText, PluginContext, PluginError, PluginManifest,
    PluginReadContext, PluginShortcutSpec, TERMINAL_PLUGIN_ID, TerminalRuntimeService,
    TerminalRuntimeServiceKey, WorkbenchPlugin,
};
use gpui_kit::assets::IconName;
use gpui_kit::{App, Window};

use crate::backend::{TerminalBackendFactory, TerminalBackendKey};
use crate::runtime::TerminalRuntimeController;

pub struct TerminalToggleCommand;
impl CommandMarker for TerminalToggleCommand {
    const ID: &'static str = "terminal.toggle";
}

pub struct TerminalNewSessionCommand;
impl CommandMarker for TerminalNewSessionCommand {
    const ID: &'static str = "terminal.new_session";
}

struct TerminalCommandProvider;

impl CommandProvider for TerminalCommandProvider {
    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        let toggle_kb = KeybindingSpec::new("ctrl-`", KeybindingContext::Global);
        vec![
            CommandSpec::for_marker::<TerminalToggleCommand>(
                "Terminal",
                "Toggle Integrated Terminal",
                IconName::SquareTerminal,
            )
            .with_default_keybinding(toggle_kb)
            .with_keywords(vec![
                "terminal".into(),
                "shell".into(),
                "pty".into(),
                "终端".into(),
            ]),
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
        ]
    }

    fn execute(
        &self,
        command_id: &str,
        ctx: PluginContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> bool {
        match command_id {
            TerminalToggleCommand::ID => {
                ctx.nav.toggle_terminal(cx);
                true
            }
            TerminalNewSessionCommand::ID => {
                ctx.nav.new_terminal_session(cx);
                true
            }
            _ => false,
        }
    }
}

/// Built-in [`WorkbenchPlugin`] for the integrated terminal panel.
#[derive(Default)]
pub struct TerminalPlugin {
    backend_factory: Option<Rc<dyn TerminalBackendFactory>>,
    runtime: RefCell<Option<Rc<TerminalRuntimeController>>>,
}

impl TerminalPlugin {
    pub const ID: &'static str = TERMINAL_PLUGIN_ID;

    pub fn new() -> Self {
        Self {
            backend_factory: None,
            runtime: RefCell::new(None),
        }
    }

    /// Configures the host-provided [`TerminalBackendFactory`] registered under
    /// [`TerminalBackendKey`] when this plugin activates.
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
        let runtime = Rc::new(TerminalRuntimeController::new(self.backend_factory.clone()));
        *self.runtime.borrow_mut() = Some(Rc::clone(&runtime));
        registrar.provide_service::<TerminalRuntimeServiceKey>(
            Rc::clone(&runtime) as Rc<dyn TerminalRuntimeService>
        );
        #[cfg(any(test, feature = "test-support"))]
        registrar.provide_service::<crate::runtime::TerminalTestServiceKey>(
            runtime as Rc<dyn crate::runtime::TerminalTestService>,
        );
        let toggle_kb = KeybindingSpec::new("ctrl-`", KeybindingContext::Global);
        registrar.register_command_provider(Rc::new(TerminalCommandProvider));
        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<TerminalToggleCommand>(
                LocalizedText::bilingual("Terminal", "终端"),
                LocalizedText::bilingual("Toggle Integrated Terminal", "切换集成终端"),
            )
            .with_default_keybinding(toggle_kb),
        );
        Ok(())
    }

    fn on_deactivate(&self, _cx: &mut App) {
        if let Some(runtime) = self.runtime.borrow_mut().take() {
            runtime.clear_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_plugin_declares_startup_activation() {
        let plugin = TerminalPlugin::new();
        assert_eq!(plugin.id(), TerminalPlugin::ID);
        assert_eq!(plugin.manifest().activation, ActivationPolicy::Startup);
        assert!(plugin.manifest().toggleable);
    }
}
