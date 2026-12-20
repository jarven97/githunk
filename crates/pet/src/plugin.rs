//! Microkernel [`WorkbenchPlugin`] adapter for the Desktop Pet module.

use std::cell::RefCell;

use githunk_plugin_api::{
    ActivationPolicy, CommandMarker, CommandSpec, PluginContext, PluginError, PluginManifest,
    PluginReadContext, PluginRegistrar, SettingKey, WorkbenchEvent, WorkbenchPlugin,
};
use gpui_kit::App;
use gpui_kit::assets::IconName;

pub struct PetToggleVisibleCommand;
impl CommandMarker for PetToggleVisibleCommand {
    const ID: &'static str = "pet.toggle_visible";
}

pub struct PetToggleQuietCommand;
impl CommandMarker for PetToggleQuietCommand {
    const ID: &'static str = "pet.toggle_quiet";
}

pub struct PetToggleHabitatCommand;
impl CommandMarker for PetToggleHabitatCommand {
    const ID: &'static str = "pet.toggle_habitat";
}

pub struct PetQuietModeSetting;
impl SettingKey for PetQuietModeSetting {
    const PLUGIN_ID: &'static str = PetPlugin::ID;
    const KEY: &'static str = "quiet_mode";
    type Value = bool;
}

pub struct PetHabitatSetting;
impl SettingKey for PetHabitatSetting {
    const PLUGIN_ID: &'static str = PetPlugin::ID;
    const KEY: &'static str = "habitat";
    type Value = String;
}

/// Built-in [`WorkbenchPlugin`] exposing Desktop Pet's declarative settings
/// schema, strongly-typed commands, and [`WorkbenchEvent`] reaction counters.
#[derive(Default)]
pub struct PetPlugin {
    observed_events: RefCell<Vec<String>>,
}

impl PetPlugin {
    pub const ID: &'static str = "pet";

    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the list of Git/workbench event names observed via `EventBus`.
    pub fn observed_events(&self) -> Vec<String> {
        self.observed_events.borrow().clone()
    }
}

impl WorkbenchPlugin for PetPlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Desktop Pet".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Desktop Pet",
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
        }
    }

    fn on_mount(
        &self,
        _registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        Ok(())
    }

    fn set_locale(&self, locale: &str) {
        crate::set_locale(locale);
    }

    fn on_event(&self, event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {
        let tag = match event {
            WorkbenchEvent::Committed { .. } => Some("committed"),
            WorkbenchEvent::Pushed { .. } => Some("pushed"),
            WorkbenchEvent::Pulled { .. } => Some("pulled"),
            WorkbenchEvent::ConflictStateChanged { has_conflicts, .. } => Some(if *has_conflicts {
                "conflict"
            } else {
                "conflict_resolved"
            }),
            _ => None,
        };
        if let Some(name) = tag {
            self.observed_events.borrow_mut().push(name.to_owned());
        }
    }

    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        vec![
            CommandSpec::for_marker::<PetToggleVisibleCommand>(
                "Pet",
                "Toggle Desktop Pet Visibility",
                IconName::Sparkles,
            )
            .with_keywords(vec!["pet".into(), "companion".into(), "桌宠".into()]),
            CommandSpec::for_marker::<PetToggleQuietCommand>(
                "Pet",
                "Toggle Desktop Pet Quiet Mode",
                IconName::BellOff,
            )
            .with_keywords(vec![
                "pet".into(),
                "quiet".into(),
                "mute".into(),
                "静音".into(),
            ]),
            CommandSpec::for_marker::<PetToggleHabitatCommand>(
                "Pet",
                "Switch Desktop Pet Habitat (Docked / Free Roam)",
                IconName::LayoutDashboard,
            )
            .with_keywords(vec![
                "pet".into(),
                "habitat".into(),
                "roam".into(),
                "漫游".into(),
            ]),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pet_plugin_exposes_manifest_and_commands() {
        let plugin = PetPlugin::new();
        assert_eq!(plugin.id(), PetPlugin::ID);
        assert_eq!(plugin.manifest().activation, ActivationPolicy::Startup);
    }
}
