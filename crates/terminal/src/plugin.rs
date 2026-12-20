//! Microkernel [`WorkbenchPlugin`] adapter for the cross-platform integrated
//! terminal module.
//!
//! Host applications (`apps/desktop`, `apps/web`) inject their platform
//! [`TerminalBackendFactory`] via [`TerminalPlugin::with_backend_factory`],
//! which `TerminalPlugin::on_mount` registers under [`TerminalBackendKey`] in
//! `ServiceRegistry`.

use std::rc::Rc;

use githunk_plugin_api::{
    ActivationPolicy, CommandMarker, CommandSpec, KeybindingContext, KeybindingSpec, PluginError,
    PluginManifest, PluginReadContext, PluginRegistrar, SettingFieldKind, SettingFieldSpec,
    SettingKey, SettingsSectionSpec, WorkbenchPlugin,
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

pub struct TerminalFontSizeSetting;
impl SettingKey for TerminalFontSizeSetting {
    const PLUGIN_ID: &'static str = TerminalPlugin::ID;
    const KEY: &'static str = "font_size";
    type Value = f64;
}

/// Built-in [`WorkbenchPlugin`] for the integrated terminal panel.
#[derive(Default)]
pub struct TerminalPlugin {
    backend_factory: Option<Rc<dyn TerminalBackendFactory>>,
}

impl TerminalPlugin {
    pub const ID: &'static str = "githunk.terminal";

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

    pub fn settings_section() -> SettingsSectionSpec {
        SettingsSectionSpec {
            plugin_id: Self::ID,
            title: "Integrated Terminal".to_owned(),
            description: Some("Shell session defaults and terminal typography.".to_owned()),
            fields: vec![SettingFieldSpec {
                key: TerminalFontSizeSetting::KEY.to_owned(),
                label: "Terminal Font Size".to_owned(),
                description: Some(
                    "Font size in points for integrated terminal sessions.".to_owned(),
                ),
                kind: SettingFieldKind::Number {
                    default: 13.0,
                    min: Some(9.0),
                    max: Some(24.0),
                },
            }],
        }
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
            activation: ActivationPolicy::OnViewOpen("terminal"),
        }
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        if let Some(factory) = &self.backend_factory {
            registrar.provide_service::<TerminalBackendKey>(Rc::clone(factory));
        }
        registrar.register_settings_section(Self::settings_section());
        registrar.register_command(
            CommandSpec::for_marker::<TerminalToggleCommand>(
                "Terminal",
                "Toggle Integrated Terminal",
                IconName::SquareTerminal,
            )
            .with_default_keybinding(KeybindingSpec::new("ctrl-`", KeybindingContext::Global))
            .with_keywords(vec![
                "terminal".into(),
                "shell".into(),
                "pty".into(),
                "终端".into(),
            ]),
        );
        Ok(())
    }

    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        vec![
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_plugin_declares_lazy_view_activation_and_settings() {
        let plugin = TerminalPlugin::new();
        assert_eq!(plugin.id(), TerminalPlugin::ID);
        assert_eq!(
            plugin.manifest().activation,
            ActivationPolicy::OnViewOpen("terminal")
        );
        let schema = TerminalPlugin::settings_section();
        assert_eq!(schema.fields.len(), 1);
        assert_eq!(schema.fields[0].key, TerminalFontSizeSetting::KEY);
    }
}
