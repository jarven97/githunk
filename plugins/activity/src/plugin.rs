//! Microkernel [`WorkbenchPlugin`] adapter for the Activity statistics module.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, ActivitySummaryService, ActivitySummaryServiceKey,
    CommandMarker, CommandProvider, CommandSpec, KeybindingContext, KeybindingSpec, LocalizedText,
    MenuTarget, PluginContext, PluginError, PluginManifest, PluginReadContext, PluginRegistrar,
    PluginShortcutSpec, UiItemContribution, UiSlot, ViewContribution, ViewSlot, WorkbenchEvent,
    WorkbenchPlugin,
};
use githunk_shell_services::{
    ActivityMonthlyReportHostService, ActivityMonthlyReportHostServiceKey, MailmapPreferenceKey,
    MailmapPreferenceProvider,
};
use gpui_kit::assets::IconName;
use gpui_kit::{App, Window};

use crate::ActivityLaunchTarget;
use crate::model::ActivityDimension;
use crate::runtime::{
    ActivityControllerHandle, ActivityControllerService, ActivityControllerServiceKey,
    ActivityRuntimeController,
};

pub const ACTIVITY_PLUGIN_ID: &str = "activity";
pub const ACTIVITY_ALL_REPOS_VIEW_ID: &str = "activity.all_repos";
pub const ACTIVITY_AUTHOR_VIEW_ID: &str = "activity.author";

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

pub struct ActivityViewAuthorCommand;
impl CommandMarker for ActivityViewAuthorCommand {
    const ID: &'static str = "activity.view_author";
}

struct ActivityCommandProvider {
    controller: Rc<ActivityRuntimeController>,
}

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
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        match command_id {
            ActivityOpenCommand::ID | ActivityRefreshCommand::ID => {
                self.controller
                    .select_dimension(ActivityDimension::AllRepositories, window, cx);
                if let Some(panel_nav) = ctx
                    .services
                    .get::<githunk_shell_services::BuiltinPanelNavigatorKey>()
                {
                    panel_nav
                        .0
                        .open_hub_plugin_section(ACTIVITY_ALL_REPOS_VIEW_ID, cx);
                }
                true
            }
            ActivityViewAuthorCommand::ID => {
                let email = ctx
                    .menu_context
                    .target_commit_author_email
                    .unwrap_or_default();
                let name = ctx
                    .menu_context
                    .target_commit_author_name
                    .unwrap_or_default();
                self.controller.open_target(
                    Some(ActivityLaunchTarget::Author { email, name }),
                    window,
                    cx,
                );
                if let Some(panel_nav) = ctx
                    .services
                    .get::<githunk_shell_services::BuiltinPanelNavigatorKey>()
                {
                    panel_nav
                        .0
                        .open_hub_plugin_section(ACTIVITY_AUTHOR_VIEW_ID, cx);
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
    cache_dir: Option<PathBuf>,
    runtime: RefCell<Option<Rc<ActivityRuntimeController>>>,
    #[cfg(test)]
    invalidated_repos: RefCell<Vec<PathBuf>>,
}

impl ActivityPlugin {
    pub const ID: &'static str = ACTIVITY_PLUGIN_ID;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_cache_dir(mut self, dir: PathBuf) -> Self {
        self.cache_dir = Some(dir);
        self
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
        let controller = Rc::new(ActivityRuntimeController::new(
            registrar.settings(),
            registrar.services(),
            self.cache_dir.clone(),
        ));
        *self.runtime.borrow_mut() = Some(Rc::clone(&controller));
        let handle = Rc::new(ActivityControllerHandle(Rc::clone(&controller)));
        registrar.provide_service::<ActivityControllerServiceKey>(
            Rc::clone(&handle) as Rc<dyn ActivityControllerService>
        );
        registrar.provide_service::<ActivitySummaryServiceKey>(
            Rc::clone(&handle) as Rc<dyn ActivitySummaryService>
        );
        registrar.provide_service::<ActivityMonthlyReportHostServiceKey>(
            Rc::clone(&handle) as Rc<dyn ActivityMonthlyReportHostService>
        );
        registrar
            .provide_service::<MailmapPreferenceKey>(handle as Rc<dyn MailmapPreferenceProvider>);
        let panel_ctrl = Rc::clone(&controller);
        registrar.register_view(ViewContribution::new(
            "activity.settings.panel",
            ViewSlot::SettingsPageHeader { page_id: Self::ID },
            rust_i18n::t!("settings.activity.aliases_title").into_owned(),
            IconName::Activity,
            Rc::new(move |_, window, cx| panel_ctrl.ensure_settings_panel_element(window, cx)),
        ));
        let all_repos_render_ctrl = Rc::clone(&controller);
        let all_repos_activate_ctrl = Rc::clone(&controller);
        let all_repos_header_ctrl = Rc::clone(&controller);
        registrar.register_view(
            ViewContribution::new(
                ACTIVITY_ALL_REPOS_VIEW_ID,
                ViewSlot::NavigationPage,
                rust_i18n::t!("activity.nav.all_repos").into_owned(),
                IconName::FolderGit2,
                Rc::new(move |_, window, cx| all_repos_render_ctrl.ensure_view_element(window, cx)),
            )
            .with_on_activate(Rc::new(move |_, window, cx| {
                all_repos_activate_ctrl.select_dimension(
                    ActivityDimension::AllRepositories,
                    window,
                    cx,
                );
            }))
            .with_header_render(Rc::new(move |hoisted, _, window, cx| {
                all_repos_header_ctrl.render_header_parts(hoisted, window, cx)
            }))
            .with_localized_title(LocalizedText::bilingual("Repositories", "仓库"))
            .with_order(10),
        );
        let author_render_ctrl = Rc::clone(&controller);
        let author_activate_ctrl = Rc::clone(&controller);
        let author_header_ctrl = Rc::clone(&controller);
        registrar.register_view(
            ViewContribution::new(
                ACTIVITY_AUTHOR_VIEW_ID,
                ViewSlot::NavigationPage,
                rust_i18n::t!("activity.nav.author").into_owned(),
                IconName::Users,
                Rc::new(move |_, window, cx| author_render_ctrl.ensure_view_element(window, cx)),
            )
            .with_on_activate(Rc::new(move |_, window, cx| {
                author_activate_ctrl.select_dimension(ActivityDimension::Author, window, cx);
            }))
            .with_header_render(Rc::new(move |hoisted, _, window, cx| {
                author_header_ctrl.render_header_parts(hoisted, window, cx)
            }))
            .with_localized_title(LocalizedText::bilingual("Author", "按作者"))
            .with_order(20),
        );
        registrar.register_command_provider(Rc::new(ActivityCommandProvider { controller }));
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

    fn on_locale_changed(&self, _locale: &str, window: &mut Window, cx: &mut App) {
        if let Some(ctrl) = self.runtime.borrow().as_ref() {
            ctrl.refresh_locale(window, cx);
        }
    }

    fn evict_idle_views(&self, now: web_time::Instant, _cx: &mut App) -> usize {
        if let Some(ctrl) = self.runtime.borrow().as_ref()
            && ctrl.evict_if_idle(now, crate::runtime::ACTIVITY_VIEW_IDLE_TTL)
        {
            1
        } else {
            0
        }
    }

    fn page_sidebar_collapsed(&self, cx: &App) -> Option<bool> {
        self.runtime
            .borrow()
            .as_ref()
            .map(|ctrl| ctrl.page_sidebar_collapsed(cx))
    }

    fn toggle_page_sidebar(&self, window: &mut Window, cx: &mut App) -> bool {
        let ctrl = self.runtime.borrow().as_ref().map(Rc::clone);
        ctrl.is_some_and(|ctrl| ctrl.toggle_page_sidebar(window, cx))
    }

    fn on_event(&self, event: &WorkbenchEvent, _ctx: &PluginContext, cx: &mut App) {
        match event {
            WorkbenchEvent::PluginSettingChanged { plugin_id, .. } if plugin_id == Self::ID => {
                if let Some(ctrl) = self.runtime.borrow().as_ref() {
                    ctrl.reload_preferences(cx);
                }
            }
            WorkbenchEvent::PluginSettingsReloaded => {
                if let Some(ctrl) = self.runtime.borrow().as_ref() {
                    ctrl.reload_preferences(cx);
                }
            }
            WorkbenchEvent::PluginTabClosed { plugin_id } if plugin_id == Self::ID => {
                if let Some(ctrl) = self.runtime.borrow().as_ref() {
                    ctrl.clear_view();
                }
            }
            WorkbenchEvent::PluginPageVisibilityChanged { plugin_id, visible }
                if plugin_id == Self::ID =>
            {
                if let Some(ctrl) = self.runtime.borrow().as_ref() {
                    ctrl.set_visible(*visible, cx);
                    if *visible {
                        ctrl.refresh_if_needed(cx);
                    }
                }
            }
            WorkbenchEvent::PluginActivated { .. } | WorkbenchEvent::PluginDeactivated { .. } => {
                if let Some(ctrl) = self.runtime.borrow().as_ref() {
                    ctrl.sync_report_renderer_state(cx);
                }
            }
            WorkbenchEvent::ActivityDataInvalidated { .. } => {
                if let Some(ctrl) = self.runtime.borrow().as_ref() {
                    ctrl.notify_data_invalidated(cx);
                }
            }
            WorkbenchEvent::RepoDataChanged { common_dir } => {
                if let Some(ctrl) = self.runtime.borrow().as_ref() {
                    ctrl.invalidate_repo(common_dir, cx);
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

    fn ui_items(&self, slot: UiSlot, _ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
        match slot {
            UiSlot::ContextMenu(MenuTarget::Commit) => vec![UiItemContribution::new(
                ActivityViewAuthorCommand::ID,
                rust_i18n::t!("activity.view_author_activity").into_owned(),
                IconName::Activity,
            )],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_backend::{BackendRouter, CompositeBackendRouter};
    use githunk_core::RepoOrigin;
    use githunk_platform::{AppHost, NoopAppHost};
    use githunk_plugin_api::{PluginMenuContext, PluginSettingsStore, ServiceRegistry};
    use std::sync::Arc;

    #[test]
    fn activity_plugin_manifest_and_command_markers_are_well_formed() {
        let plugin = ActivityPlugin::new();
        assert_eq!(plugin.id(), ActivityPlugin::ID);
        assert_eq!(ActivityOpenCommand::ID, "activity.open");
        assert_eq!(ActivityRefreshCommand::ID, "activity.refresh");
        assert_eq!(ActivityViewAuthorCommand::ID, "activity.view_author");
        assert!(plugin.take_invalidated_repos().is_empty());
    }

    #[test]
    fn activity_plugin_contributes_commit_context_menu_item() {
        let plugin = ActivityPlugin::new();
        let store = Rc::new(PluginSettingsStore::default());
        let host: Arc<dyn AppHost> = Arc::new(NoopAppHost);
        let router: Rc<dyn BackendRouter> = Rc::new(CompositeBackendRouter::new(RepoOrigin::Local));
        let services = Rc::new(ServiceRegistry::new());
        let ctx = PluginReadContext {
            active_repo: None,
            host: &host,
            router: &router,
            services: services.read_view(),
            settings: store.read_view(ActivityPlugin::ID),
            menu_context: PluginMenuContext::default(),
        };

        let commit_items = plugin.ui_items(UiSlot::ContextMenu(MenuTarget::Commit), &ctx);
        assert_eq!(commit_items.len(), 1);
        assert_eq!(commit_items[0].id, ActivityViewAuthorCommand::ID);

        let branch_items = plugin.ui_items(UiSlot::ContextMenu(MenuTarget::BranchItem), &ctx);
        assert!(branch_items.is_empty());
    }

    #[test]
    fn activity_plugin_registers_ordered_navigation_pages_and_monthly_report_host() {
        let cx = gpui_kit::TestAppContext::single();
        cx.update(|cx| {
            let mut host = githunk_plugin_api::PluginHost::new();
            host.register(Rc::new(ActivityPlugin::new()));
            host.mount_all(cx).expect("mount activity plugin");

            let nav_views = host.views_for_slot(ViewSlot::NavigationPage);
            let ids: Vec<&str> = nav_views.iter().map(|v| v.id).collect();
            assert_eq!(
                ids,
                vec![ACTIVITY_ALL_REPOS_VIEW_ID, ACTIVITY_AUTHOR_VIEW_ID]
            );
            assert!(nav_views.iter().all(|v| v.on_activate.is_some()));
            assert!(nav_views.iter().all(|v| v.header_render.is_some()));
            assert!(
                host.services().has::<ActivityMonthlyReportHostServiceKey>(),
                "ActivityPlugin must expose ActivityMonthlyReportHostServiceKey for report plugins"
            );
        });
    }
}
