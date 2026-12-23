//! Microkernel [`WorkbenchPlugin`] adapter for the Activity statistics module.

use std::cell::RefCell;
#[cfg(test)]
use std::path::PathBuf;
use std::rc::Rc;

use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, CommandMarker, CommandProvider, CommandSpec,
    KeybindingContext, KeybindingSpec, LocalizedText, PluginContext, PluginError, PluginManifest,
    PluginReadContext, PluginRegistrar, PluginShortcutSpec, ViewContribution, ViewSlot,
    WorkbenchEvent, WorkbenchPlugin,
};
use githunk_shell_services::{ACTIVITY_PLUGIN_ID, ActivityRuntimeServiceKey};

pub const ACTIVITY_ALL_REPOS_VIEW_ID: &str = "activity.all_repos";
pub const ACTIVITY_AUTHOR_VIEW_ID: &str = "activity.author";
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

pub struct ActivitySettingsCommand;
impl CommandMarker for ActivitySettingsCommand {
    const ID: &'static str = "activity.settings";
}

struct ActivityCommandProvider;

impl CommandProvider for ActivityCommandProvider {
    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        let cat_view = rust_i18n::t!("command_palette.category.view").into_owned();
        let cat_settings = rust_i18n::t!("command_palette.category.settings").into_owned();
        vec![
            CommandSpec::for_marker::<ActivityOpenCommand>(
                cat_view.clone(),
                rust_i18n::t!("command_palette.action.open_activity").into_owned(),
                IconName::Activity,
            )
            .with_default_keybinding(
                KeybindingSpec::new("cmd-shift-a", KeybindingContext::Global)
                    .with_non_macos("ctrl-shift-a"),
            )
            .with_mru_key("view.open_activity")
            .with_keywords(vec![
                "open".into(),
                "activity".into(),
                "stats".into(),
                "review".into(),
                "report".into(),
                "insights".into(),
                "打开".into(),
                "活跃度".into(),
                "统计".into(),
                "报表".into(),
            ]),
            CommandSpec::for_marker::<ActivityRefreshCommand>(
                cat_view,
                rust_i18n::t!("command_palette.action.refresh_activity").into_owned(),
                IconName::RefreshCw,
            )
            .with_keywords(vec![
                "activity".into(),
                "refresh".into(),
                "刷新统计".into(),
                "刷新活跃度".into(),
            ]),
            CommandSpec::for_marker::<ActivitySettingsCommand>(
                cat_settings,
                rust_i18n::t!("command_palette.action.open_settings_activity").into_owned(),
                IconName::Activity,
            )
            .with_mru_key("settings.activity")
            .with_keywords(vec![
                "open".into(),
                "settings".into(),
                "activity".into(),
                "alias".into(),
                "打开".into(),
                "活跃度设置".into(),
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
                if let Some(panel_nav) = ctx
                    .services
                    .get::<githunk_shell_services::BuiltinPanelNavigatorKey>()
                {
                    panel_nav.0.open_activity(cx);
                }
                true
            }
            ActivitySettingsCommand::ID => {
                ctx.nav.open_settings_page(ActivityPlugin::ID, cx);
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

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        crate::settings::register_activity_settings_sections(registrar);
        Ok(())
    }

    fn set_locale(&self, locale: &str) {
        crate::set_locale(locale);
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        let controller = Rc::new(crate::runtime::ActivityRuntimeController::new(
            registrar.settings(),
            registrar.services(),
        ));
        *self.runtime.borrow_mut() = Some(Rc::clone(&controller));
        registrar.provide_service::<ActivityRuntimeServiceKey>(Rc::new(
            crate::runtime::ActivityRuntimeHandle(Rc::clone(&controller)),
        ));
        let panel_ctrl = Rc::clone(&controller);
        registrar.register_view(ViewContribution::new(
            "activity.settings.panel",
            ViewSlot::SettingsPageHeader { page_id: Self::ID },
            rust_i18n::t!("settings.activity.aliases_title").into_owned(),
            IconName::Activity,
            Rc::new(move |_, window, cx| panel_ctrl.ensure_settings_panel_element(window, cx)),
        ));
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

    fn on_event(&self, event: &WorkbenchEvent, _ctx: &PluginContext, cx: &mut App) {
        match event {
            WorkbenchEvent::PluginSettingChanged { plugin_id, .. } if plugin_id == Self::ID => {
                if let Some(ctrl) = self.runtime.borrow().as_ref() {
                    ctrl.reload_preferences(cx);
                }
            }
            #[cfg(test)]
            WorkbenchEvent::Committed { worktree_path, .. } => {
                self.invalidated_repos
                    .borrow_mut()
                    .push(worktree_path.clone());
            }
            _ => {}
        }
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
