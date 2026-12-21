//! Microkernel [`WorkbenchPlugin`] adapter for the Activity statistics module.

use std::cell::RefCell;
use std::path::PathBuf;

use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, CommandMarker, CommandSpec, KeybindingContext,
    KeybindingSpec, PluginContext, PluginError, PluginManifest, PluginReadContext,
    WorkbenchEvent, WorkbenchPlugin,
};
use gpui_kit::App;
use gpui_kit::assets::IconName;

pub struct ActivityOpenCommand;
impl CommandMarker for ActivityOpenCommand {
    const ID: &'static str = "activity.open";
}

pub struct ActivityRefreshCommand;
impl CommandMarker for ActivityRefreshCommand {
    const ID: &'static str = "activity.refresh";
}

/// Built-in [`WorkbenchPlugin`] for the Activity navigation page and commit
/// cache invalidation listener.
#[derive(Default)]
pub struct ActivityPlugin {
    invalidated_repos: RefCell<Vec<PathBuf>>,
}

impl ActivityPlugin {
    pub const ID: &'static str = "activity";

    pub fn new() -> Self {
        Self::default()
    }

    pub fn take_invalidated_repos(&self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.invalidated_repos.borrow_mut())
    }
}

impl WorkbenchPlugin for ActivityPlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Activity & Insights".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Activity & Insights",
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
        registrar.register_command(
            CommandSpec::for_marker::<ActivityOpenCommand>(
                "Navigation",
                "Open Activity Overview",
                IconName::ChartPie,
            )
            .with_default_keybinding(
                KeybindingSpec::new("cmd-shift-a", KeybindingContext::Global)
                    .with_non_macos("ctrl-shift-a"),
            )
            .with_keywords(vec![
                "activity".into(),
                "stats".into(),
                "insights".into(),
                "统计".into(),
            ]),
        );
        Ok(())
    }

    fn on_deactivate(&self, _cx: &mut App) {
        self.invalidated_repos.borrow_mut().clear();
    }

    fn on_event(&self, event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {
        if let WorkbenchEvent::Committed { worktree_path, .. } = event {
            self.invalidated_repos
                .borrow_mut()
                .push(worktree_path.clone());
        }
    }

    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        vec![
            CommandSpec::for_marker::<ActivityRefreshCommand>(
                "Navigation",
                "Refresh Activity Statistics",
                IconName::RefreshCw,
            )
            .with_keywords(vec![
                "activity".into(),
                "refresh".into(),
                "刷新统计".into(),
            ]),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_plugin_manifest_and_command_markers_are_well_formed() {
        let plugin = ActivityPlugin::new();
        assert_eq!(plugin.id(), ActivityPlugin::ID);
        assert_eq!(ActivityOpenCommand::ID, "activity.open");
        assert_eq!(ActivityRefreshCommand::ID, "activity.refresh");
        assert!(plugin.take_invalidated_repos().is_empty());
    }
}
