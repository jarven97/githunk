//! Built-in [`WorkbenchPlugin`] for the bottom Log Panel (`AppLog`, `RepoLog`,
//! and `Reflog` tabs).

use std::rc::Rc;

use githunk_plugin_api::{
    ActivationPolicy, CommandMarker, CommandProvider, CommandSpec, PluginContext, PluginError,
    PluginManifest, PluginReadContext, PluginRegistrar, WorkbenchPlugin,
};
use gpui_kit::assets::IconName;
use gpui_kit::{App, Window};

pub struct LogOpenAppCommand;
impl CommandMarker for LogOpenAppCommand {
    const ID: &'static str = "log_panel.open_app_log";
}

pub struct LogOpenRepoCommand;
impl CommandMarker for LogOpenRepoCommand {
    const ID: &'static str = "log_panel.open_repo_log";
}

pub struct LogOpenReflogCommand;
impl CommandMarker for LogOpenReflogCommand {
    const ID: &'static str = "log_panel.open_reflog";
}

struct LogPanelCommandProvider;

impl CommandProvider for LogPanelCommandProvider {
    fn commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        LogPanelPlugin::build_commands(ctx)
    }

    fn execute(
        &self,
        command_id: &str,
        ctx: PluginContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let tab = match command_id {
            LogOpenAppCommand::ID => "app_log",
            LogOpenRepoCommand::ID => "repo_log",
            LogOpenReflogCommand::ID => "reflog",
            _ => return false,
        };
        ctx.nav.open_bottom_panel_tab(tab, cx);
        true
    }
}

/// Built-in [`WorkbenchPlugin`] unifying AppLog, RepoLog, and Reflog bottom
/// panel tab commands.
#[derive(Default)]
pub struct LogPanelPlugin;

impl LogPanelPlugin {
    pub const ID: &'static str = "log_panel";

    pub fn new() -> Self {
        Self
    }

    pub(crate) fn build_commands(ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        let has_repo = ctx.active_repo.is_some();
        let cat_logs = crate::t!("command_palette.category.logs").to_string();
        vec![
            CommandSpec::for_marker::<LogOpenAppCommand>(
                cat_logs.clone(),
                crate::t!("command_palette.action.open_app_log").to_string(),
                IconName::FileText,
            )
            .with_keywords(vec![
                "log".into(),
                "app".into(),
                "output".into(),
                "日志".into(),
                "应用日志".into(),
            ]),
            CommandSpec::for_marker::<LogOpenRepoCommand>(
                cat_logs.clone(),
                crate::t!("command_palette.action.open_repo_log").to_string(),
                IconName::FileTerminal,
            )
            .with_disabled(!has_repo)
            .with_keywords(vec![
                "log".into(),
                "git".into(),
                "repo".into(),
                "日志".into(),
                "仓库日志".into(),
            ]),
            CommandSpec::for_marker::<LogOpenReflogCommand>(
                cat_logs,
                crate::t!("command_palette.action.open_reflog").to_string(),
                IconName::Clock,
            )
            .with_disabled(!has_repo)
            .with_keywords(vec![
                "reflog".into(),
                "git".into(),
                "history".into(),
                "恢复".into(),
            ]),
        ]
    }
}

impl WorkbenchPlugin for LogPanelPlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Bottom Panel & Logs".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Bottom Panel & Logs",
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
            toggleable: false,
        }
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.register_command_provider(Rc::new(LogPanelCommandProvider));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    struct DummyHost;
    impl githunk_platform::AppHost for DummyHost {
        fn capabilities(&self) -> githunk_platform::HostCapabilities {
            githunk_platform::HostCapabilities::desktop()
        }
    }

    #[test]
    fn log_panel_plugin_declares_command_markers() {
        let plugin = LogPanelPlugin::new();
        assert_eq!(plugin.id(), LogPanelPlugin::ID);
        assert_eq!(LogOpenAppCommand::ID, "log_panel.open_app_log");
        assert_eq!(LogOpenRepoCommand::ID, "log_panel.open_repo_log");
        assert_eq!(LogOpenReflogCommand::ID, "log_panel.open_reflog");
    }

    #[test]
    fn log_panel_plugin_commands_respect_locale() {
        let _locale_guard = crate::lock_locale_for_test();
        githunk_ui::i18n::apply_locale("zh-CN");
        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(DummyHost);
        let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
            githunk_backend::CompositeBackendRouter::new(githunk_core::RepoOrigin::Local),
        );
        let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
        let settings = Rc::new(githunk_plugin_api::PluginSettingsStore::default());
        let ctx = PluginReadContext {
            active_repo: None,
            host: &host,
            router: &router,
            services: services.read_view(),
            settings: settings.read_view(LogPanelPlugin::ID),
            menu_context: Default::default(),
        };
        let cmds = LogPanelPlugin::build_commands(&ctx);
        assert_eq!(cmds.len(), 3);
        assert_eq!(cmds[0].category, "日志");
        assert_eq!(cmds[0].label, "打开应用日志");
        assert_eq!(cmds[1].label, "打开仓库 Git 日志");
        assert_eq!(cmds[2].label, "打开 Git Reflog");
    }
}
