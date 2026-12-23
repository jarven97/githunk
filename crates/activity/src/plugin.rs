//! Microkernel [`WorkbenchPlugin`] adapter for the Activity statistics module.

use std::cell::RefCell;
#[cfg(test)]
use std::path::PathBuf;
use std::rc::Rc;

pub use githunk_plugin_api::{ACTIVITY_ALL_REPOS_VIEW_ID, ACTIVITY_AUTHOR_VIEW_ID};
use githunk_plugin_api::{
    ACTIVITY_PLUGIN_ID, ActivationPolicy, ActivePluginRegistrar, ActivityRuntimeServiceKey,
    CommandMarker, CommandProvider, CommandSpec, KeybindingContext, KeybindingSpec, LocalizedText,
    PluginContext, PluginError, PluginManifest, PluginReadContext, PluginShortcutSpec,
    ViewContribution, ViewSlot, WorkbenchEvent, WorkbenchPlugin,
};
use gpui_kit::assets::IconName;
use gpui_kit::{App, IntoElement as _, Window, div};

pub struct ActivityOpenCommand;
impl CommandMarker for ActivityOpenCommand {
    const ID: &'static str = "activity.open";
}

pub struct ActivityRefreshCommand;
impl CommandMarker for ActivityRefreshCommand {
    const ID: &'static str = "activity.refresh";
}

struct ActivityCommandProvider;

impl CommandProvider for ActivityCommandProvider {
    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        vec![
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

    fn execute(
        &self,
        command_id: &str,
        ctx: PluginContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> bool {
        match command_id {
            ActivityOpenCommand::ID | ActivityRefreshCommand::ID => {
                ctx.nav.open_activity(cx);
                true
            }
            _ => false,
        }
    }
}

/// Built-in [`WorkbenchPlugin`] for the Activity navigation page and commit
/// cache invalidation listener.
#[derive(Default)]
pub struct ActivityPlugin {
    runtime: RefCell<Option<Rc<crate::runtime::ActivityRuntimeController>>>,
    #[cfg(test)]
    invalidated_repos: RefCell<Vec<PathBuf>>,
}

impl ActivityPlugin {
    pub const ID: &'static str = ACTIVITY_PLUGIN_ID;

    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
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
        let controller = Rc::new(crate::runtime::ActivityRuntimeController::default());
        *self.runtime.borrow_mut() = Some(Rc::clone(&controller));
        registrar.provide_service::<ActivityRuntimeServiceKey>(controller);
        registrar.register_view(
            ViewContribution::new(
                ACTIVITY_ALL_REPOS_VIEW_ID,
                ViewSlot::NavigationPage,
                rust_i18n::t!("activity.nav.all_repos").into_owned(),
                IconName::FolderGit2,
                Rc::new(|_, _, _| div().into_any_element()),
            )
            .with_localized_title(LocalizedText::bilingual("Repositories", "仓库"))
            .with_order(10),
        );
        registrar.register_view(
            ViewContribution::new(
                ACTIVITY_AUTHOR_VIEW_ID,
                ViewSlot::NavigationPage,
                rust_i18n::t!("activity.nav.author").into_owned(),
                IconName::Users,
                Rc::new(|_, _, _| div().into_any_element()),
            )
            .with_localized_title(LocalizedText::bilingual("Author", "按作者"))
            .with_order(20),
        );
        registrar.register_command_provider(Rc::new(ActivityCommandProvider));
        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<ActivityOpenCommand>(
                LocalizedText::bilingual("Navigation", "导航"),
                LocalizedText::bilingual("Open Activity Overview", "打开活动统计"),
            )
            .with_default_keybinding(
                KeybindingSpec::new("cmd-shift-a", KeybindingContext::Global)
                    .with_non_macos("ctrl-shift-a"),
            ),
        );
        Ok(())
    }

    fn on_deactivate(&self, _cx: &mut App) {
        if let Some(ctrl) = self.runtime.borrow_mut().take() {
            ctrl.clear();
        }
        #[cfg(test)]
        self.invalidated_repos.borrow_mut().clear();
    }

    fn on_event(&self, event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {
        #[cfg(test)]
        if let WorkbenchEvent::Committed { worktree_path, .. } = event {
            self.invalidated_repos
                .borrow_mut()
                .push(worktree_path.clone());
        }
        #[cfg(not(test))]
        let _ = event;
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
