//! Built-in [`WorkbenchPlugin`] for the bottom Log Panel (`AppLog`, `RepoLog`,
//! and `Reflog` tabs).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use githunk_logger::{app_log, oplog};
use githunk_plugin_api::{
    ActivationPolicy, CommandMarker, CommandProvider, CommandSpec, PluginContext, PluginError,
    PluginManifest, PluginReadContext, PluginRegistrar, WorkbenchPlugin,
};
use githunk_shell_services::{
    LOG_PANEL_PLUGIN_ID, LogPanelAppLogFilter, LogPanelHostCallbacks, LogPanelRenderInput,
    LogPanelRuntimeService, LogPanelRuntimeServiceKey,
};
use gpui_kit::assets::IconName;
use gpui_kit::{AnyElement, App, Window};

use crate::app_log_view::{AppLogCache, build_app_log_cache};
use crate::panel::{render, render_list_body};
use crate::repo_log::{RepoLogCache, build_repo_log_cache};

pub struct LogTogglePanelCommand;
impl CommandMarker for LogTogglePanelCommand {
    const ID: &'static str = "log_panel.toggle";
}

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
        let Some(panel_nav) = ctx
            .services
            .get::<githunk_shell_services::BuiltinPanelNavigatorKey>()
        else {
            return false;
        };
        if command_id == LogTogglePanelCommand::ID {
            panel_nav.0.toggle_bottom_panel(cx);
            return true;
        }
        let tab = match command_id {
            LogOpenAppCommand::ID => "app_log",
            LogOpenRepoCommand::ID => "repo_log",
            LogOpenReflogCommand::ID => "reflog",
            _ => return false,
        };
        panel_nav.0.open_bottom_panel_tab(tab, cx);
        true
    }
}

#[derive(Default)]
struct LogPanelCacheState {
    repo_log_last_revision: u64,
    repo_log_cache: Option<RepoLogCache>,
    repo_log_loading_key: Option<(u64, Vec<PathBuf>, bool)>,
    app_log_last_revision: u64,
    app_log_cache: Option<AppLogCache>,
    app_log_loading_key: Option<(u64, LogPanelAppLogFilter)>,
}

struct LogPanelRuntime {
    state: Rc<RefCell<LogPanelCacheState>>,
}

impl LogPanelRuntimeService for LogPanelRuntime {
    fn render_panel(
        &self,
        props: LogPanelRenderInput<'_>,
        callbacks: LogPanelHostCallbacks,
        cx: &App,
    ) -> AnyElement {
        let mut state = self.state.borrow_mut();
        let state_ref = &mut *state;
        render(
            props,
            callbacks,
            &mut state_ref.repo_log_last_revision,
            &mut state_ref.repo_log_cache,
            &mut state_ref.app_log_last_revision,
            &mut state_ref.app_log_cache,
            cx,
        )
    }

    fn render_list_body(
        &self,
        props: LogPanelRenderInput<'_>,
        callbacks: LogPanelHostCallbacks,
        cx: &App,
    ) -> AnyElement {
        let mut state = self.state.borrow_mut();
        let state_ref = &mut *state;
        render_list_body(
            props,
            callbacks,
            &mut state_ref.repo_log_last_revision,
            &mut state_ref.repo_log_cache,
            &mut state_ref.app_log_last_revision,
            &mut state_ref.app_log_cache,
            cx,
        )
    }

    fn ensure_repo_log_loaded(
        &self,
        directories: Vec<PathBuf>,
        errors_only: bool,
        on_ready: Rc<dyn Fn(&mut App)>,
        cx: &mut App,
    ) {
        let current_revision = oplog::revision();
        let key = (current_revision, directories.clone(), errors_only);
        {
            let mut state = self.state.borrow_mut();
            let cache_hit = state.repo_log_cache.as_ref().is_some_and(|c| {
                c.revision == current_revision
                    && c.errors_only == errors_only
                    && c.directories == directories
            });
            if cache_hit {
                state.repo_log_loading_key = None;
                return;
            }
            if state.repo_log_loading_key.as_ref() == Some(&key) {
                return;
            }
            state.repo_log_loading_key = Some(key.clone());
        }
        let state_ref = Rc::clone(&self.state);
        cx.spawn(async move |cx| {
            let dirs_for_bg = key.1.clone();
            let rev = key.0;
            let errs = key.2;
            let built = cx
                .background_executor()
                .spawn(async move { build_repo_log_cache(rev, dirs_for_bg, errs) })
                .await;
            let should_notify = {
                let mut state = state_ref.borrow_mut();
                let not_older = state.repo_log_cache.as_ref().is_none_or(|c| {
                    c.revision <= key.0 || c.errors_only != key.2 || c.directories != key.1
                });
                let is_current_req = state.repo_log_loading_key.as_ref() == Some(&key);
                if not_older && (is_current_req || state.repo_log_loading_key.is_none()) {
                    state.repo_log_cache = Some(built);
                }
                if is_current_req {
                    state.repo_log_loading_key = None;
                }
                not_older
            };
            if should_notify {
                cx.update(|cx| on_ready(cx));
            }
        })
        .detach();
    }

    fn ensure_app_log_loaded(
        &self,
        filter: LogPanelAppLogFilter,
        on_ready: Rc<dyn Fn(&mut App)>,
        cx: &mut App,
    ) {
        let current_revision = app_log::revision();
        let key = (current_revision, filter);
        {
            let mut state = self.state.borrow_mut();
            let cache_hit = state
                .app_log_cache
                .as_ref()
                .is_some_and(|c| c.revision == current_revision && c.filter == filter);
            if cache_hit {
                state.app_log_loading_key = None;
                return;
            }
            if state.app_log_loading_key.as_ref() == Some(&key) {
                return;
            }
            state.app_log_loading_key = Some(key);
        }
        let state_ref = Rc::clone(&self.state);
        cx.spawn(async move |cx| {
            let built = cx
                .background_executor()
                .spawn(async move { build_app_log_cache(current_revision, filter) })
                .await;
            let should_notify = {
                let mut state = state_ref.borrow_mut();
                let not_older = state
                    .app_log_cache
                    .as_ref()
                    .is_none_or(|c| c.revision <= key.0 || c.filter != key.1);
                let is_current_req = state.app_log_loading_key.as_ref() == Some(&key);
                if not_older && (is_current_req || state.app_log_loading_key.is_none()) {
                    state.app_log_cache = Some(built);
                }
                if is_current_req {
                    state.app_log_loading_key = None;
                }
                not_older
            };
            if should_notify {
                cx.update(|cx| on_ready(cx));
            }
        })
        .detach();
    }

    fn clear_repo_log_cache(&self) {
        let mut state = self.state.borrow_mut();
        state.repo_log_cache = None;
        state.repo_log_loading_key = None;
    }

    fn clear_app_log_cache(&self) {
        let mut state = self.state.borrow_mut();
        state.app_log_last_revision = app_log::revision();
        state.app_log_cache = None;
        state.app_log_loading_key = None;
    }

    fn release_hidden_caches(&self) {
        let mut state = self.state.borrow_mut();
        state.repo_log_cache = None;
        state.repo_log_loading_key = None;
        state.app_log_cache = None;
        state.app_log_loading_key = None;
        oplog::release_disk_cache();
    }

    fn reset_revisions(&self, reset_repo: bool, reset_app: bool) {
        let mut state = self.state.borrow_mut();
        if reset_repo {
            state.repo_log_last_revision = 0;
        }
        if reset_app {
            state.app_log_last_revision = 0;
        }
    }
}

/// Built-in [`WorkbenchPlugin`] unifying AppLog, RepoLog, and Reflog bottom
/// panel views and commands.
pub struct LogPanelPlugin {
    state: Rc<RefCell<LogPanelCacheState>>,
}

impl Default for LogPanelPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl LogPanelPlugin {
    pub const ID: &'static str = LOG_PANEL_PLUGIN_ID;

    pub fn new() -> Self {
        Self {
            state: Rc::new(RefCell::new(LogPanelCacheState::default())),
        }
    }

    pub(crate) fn build_commands(ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        let has_repo = ctx.active_repo.is_some();
        let cat_view = rust_i18n::t!("command_palette.category.view").to_string();
        let cat_logs = rust_i18n::t!("command_palette.category.logs").to_string();
        vec![
            CommandSpec::for_marker::<LogTogglePanelCommand>(
                cat_view,
                rust_i18n::t!("command_palette.action.toggle_log_panel").to_string(),
                IconName::PanelBottomOpen,
            )
            .with_mru_key("view.log_panel")
            .with_keywords(vec![
                "open".into(),
                "close".into(),
                "show".into(),
                "hide".into(),
                "toggle".into(),
                "bottom".into(),
                "log".into(),
                "panel".into(),
                "console".into(),
                "打开".into(),
                "关闭".into(),
                "切换".into(),
                "控制台".into(),
                "底部面板".into(),
                "日志".into(),
            ]),
            CommandSpec::for_marker::<LogOpenAppCommand>(
                cat_logs.clone(),
                rust_i18n::t!("command_palette.action.open_app_log").to_string(),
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
                rust_i18n::t!("command_palette.action.open_repo_log").to_string(),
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
                rust_i18n::t!("command_palette.action.open_reflog").to_string(),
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

    fn set_locale(&self, locale: &str) {
        crate::set_locale(locale);
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.register_command_provider(Rc::new(LogPanelCommandProvider));
        registrar.provide_service::<LogPanelRuntimeServiceKey>(Rc::new(LogPanelRuntime {
            state: Rc::clone(&self.state),
        }));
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
        crate::set_locale("zh-CN");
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
        assert_eq!(cmds.len(), 4);
        assert_eq!(cmds[0].category, "视图");
        assert_eq!(cmds[0].label, "切换控制台");
        assert_eq!(cmds[0].mru_key.as_deref(), Some("view.log_panel"));
        assert_eq!(cmds[1].category, "日志");
        assert_eq!(cmds[1].label, "打开应用日志");
        assert_eq!(cmds[2].label, "打开仓库 Git 日志");
        assert_eq!(cmds[3].label, "打开 Git Reflog");
        crate::set_locale("en");
    }

    #[test]
    fn log_panel_locales_have_identical_keys() {
        let keys = |source: &str| {
            source
                .lines()
                .filter_map(|line| {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') || line.starts_with("_version:") {
                        return None;
                    }
                    line.split_once(':').map(|(key, _)| key.trim().to_string())
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(
            keys(include_str!("../locales/en.yml")),
            keys(include_str!("../locales/zh-CN.yml"))
        );
    }
}
