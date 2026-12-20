//! Built-in [`WorkbenchPlugin`] for the bottom Log Panel (`AppLog`, `RepoLog`,
//! and `Reflog` tabs).

use githunk_plugin_api::{
    ActivationPolicy, CommandMarker, CommandSpec, PluginError, PluginManifest, PluginReadContext,
    PluginRegistrar, SettingFieldKind, SettingFieldSpec, SettingKey, SettingsSectionSpec,
    WorkbenchPlugin,
};
use gpui_kit::App;
use gpui_kit::assets::IconName;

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

pub struct LogPanelAutoScrollSetting;
impl SettingKey for LogPanelAutoScrollSetting {
    const PLUGIN_ID: &'static str = LogPanelPlugin::ID;
    const KEY: &'static str = "auto_scroll";
    type Value = bool;
}

/// Built-in [`WorkbenchPlugin`] unifying AppLog, RepoLog, and Reflog bottom
/// panel tab commands and settings.
#[derive(Default)]
pub struct LogPanelPlugin;

impl LogPanelPlugin {
    pub const ID: &'static str = "githunk.log_panel";

    pub fn new() -> Self {
        Self
    }

    pub fn settings_section() -> SettingsSectionSpec {
        SettingsSectionSpec {
            plugin_id: Self::ID,
            title: "Log Panel".to_owned(),
            description: Some(
                "Application log, repository Git output, and Reflog panel preferences.".to_owned(),
            ),
            fields: vec![SettingFieldSpec {
                key: LogPanelAutoScrollSetting::KEY.to_owned(),
                label: "Auto-scroll to latest entry".to_owned(),
                description: Some(
                    "Keep the log stream scrolled to the newest Git command output.".to_owned(),
                ),
                kind: SettingFieldKind::Bool { default: true },
            }],
        }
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
        }
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.register_settings_section(Self::settings_section());
        Ok(())
    }

    fn commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use std::sync::Arc;

    struct DummyHost;
    impl githunk_platform::AppHost for DummyHost {
        fn capabilities(&self) -> githunk_platform::HostCapabilities {
            githunk_platform::HostCapabilities::desktop()
        }
    }

    #[test]
    fn log_panel_plugin_declares_schema_and_command_markers() {
        let plugin = LogPanelPlugin::new();
        assert_eq!(plugin.id(), LogPanelPlugin::ID);
        assert_eq!(LogOpenAppCommand::ID, "log_panel.open_app_log");
        assert_eq!(LogOpenRepoCommand::ID, "log_panel.open_repo_log");
        assert_eq!(LogOpenReflogCommand::ID, "log_panel.open_reflog");
        assert_eq!(LogPanelPlugin::settings_section().fields.len(), 1);
    }

    #[test]
    fn log_panel_plugin_commands_respect_locale() {
        githunk_ui::i18n::apply_locale("zh-CN");
        let plugin = LogPanelPlugin::new();
        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(DummyHost);
        let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
            githunk_backend::CompositeBackendRouter::new(githunk_git_types::RepoOrigin::Local),
        );
        let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
        let settings = Rc::new(githunk_plugin_api::PluginSettingsStore::default());
        let ctx = PluginReadContext {
            active_repo: None,
            host: &host,
            router: &router,
            services: &services,
            settings: &settings,
        };
        let cmds = plugin.commands(&ctx);
        assert_eq!(cmds.len(), 3);
        assert_eq!(cmds[0].category, "日志");
        assert_eq!(cmds[0].label, "打开应用日志");
        assert_eq!(cmds[1].label, "打开仓库 Git 日志");
        assert_eq!(cmds[2].label, "打开 Git Reflog");
    }
}
