//! Built-in [`WorkbenchPlugin`] contributing Repo Log, Reflog, and App Log
//! tabs via [`ViewSlot::BottomPanelTab`].

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::BackendRouter;
use githunk_core::{ReflogEntry, RepoOrigin};
use githunk_logger::{app_log, oplog};
use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, ActiveRepoInfo, CommandMarker, CommandProvider,
    CommandSpec, GitOperationKind, KeybindingContext, KeybindingSpec, LocalizedText, PluginContext,
    PluginError, PluginManifest, PluginReadContext, PluginRegistrar, PluginShortcutSpec,
    ServiceRegistryView, ShellNavigatorKey, ViewContribution, ViewSlot, WorkbenchEvent,
    WorkbenchPlugin,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, ScrollHandle, UniformListScrollHandle, Window};

use crate::app_log_view::{AppLogCache, build_app_log_cache, render_app_log_view};
use crate::panel::{AppLogFilter, ReflogRecoveryAction, render_reflog_view};
use crate::repo_log::{RepoLogCache, build_repo_log_cache, render_repo_log_view};

pub const LOG_PANEL_PLUGIN_ID: &str = "log_panel";
pub const LOG_PANEL_REPO_LOG_TAB_ID: &str = "repo_log";
pub const LOG_PANEL_REFLOG_TAB_ID: &str = "reflog";
pub const LOG_PANEL_APP_LOG_TAB_ID: &str = "app_log";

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
            LogOpenAppCommand::ID => LOG_PANEL_APP_LOG_TAB_ID,
            LogOpenRepoCommand::ID => LOG_PANEL_REPO_LOG_TAB_ID,
            LogOpenReflogCommand::ID => LOG_PANEL_REFLOG_TAB_ID,
            _ => return false,
        };
        panel_nav.0.open_bottom_panel_tab(tab, cx);
        true
    }
}

struct LogPanelState {
    visible: bool,
    active_tab_id: String,
    repo_log_errors_only: bool,
    repo_log_expanded_entry: Option<u64>,
    repo_log_scroll: UniformListScrollHandle,
    repo_log_last_revision: u64,
    repo_log_cache: Option<RepoLogCache>,
    repo_log_loading_key: Option<(u64, Vec<PathBuf>, bool)>,
    app_log_filter: AppLogFilter,
    app_log_scroll: UniformListScrollHandle,
    app_log_last_revision: u64,
    app_log_cache: Option<AppLogCache>,
    app_log_loading_key: Option<(u64, AppLogFilter)>,
    reflog_entries: Vec<ReflogEntry>,
    reflog_loading: bool,
    reflog_error: Option<String>,
    reflog_loaded_scope: Option<(RepoOrigin, PathBuf)>,
    reflog_scroll: ScrollHandle,
}

impl Default for LogPanelState {
    fn default() -> Self {
        Self {
            visible: false,
            active_tab_id: String::new(),
            repo_log_errors_only: false,
            repo_log_expanded_entry: None,
            repo_log_scroll: UniformListScrollHandle::new(),
            repo_log_last_revision: 0,
            repo_log_cache: None,
            repo_log_loading_key: None,
            app_log_filter: AppLogFilter::All,
            app_log_scroll: UniformListScrollHandle::new(),
            app_log_last_revision: 0,
            app_log_cache: None,
            app_log_loading_key: None,
            reflog_entries: Vec::new(),
            reflog_loading: false,
            reflog_error: None,
            reflog_loaded_scope: None,
            reflog_scroll: ScrollHandle::new(),
        }
    }
}

fn ensure_repo_log_loaded(
    state_ref: &Rc<RefCell<LogPanelState>>,
    directories: Vec<PathBuf>,
    cx: &mut App,
) {
    let current_revision = oplog::revision();
    let (errors_only, key) = {
        let mut state = state_ref.borrow_mut();
        let errors_only = state.repo_log_errors_only;
        let key = (current_revision, directories.clone(), errors_only);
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
        (errors_only, key)
    };
    let state_clone = Rc::clone(state_ref);
    cx.spawn(async move |cx| {
        let dirs_for_bg = key.1.clone();
        let rev = key.0;
        let built = cx
            .background_executor()
            .spawn(async move { build_repo_log_cache(rev, dirs_for_bg, errors_only) })
            .await;
        let should_notify = {
            let mut state = state_clone.borrow_mut();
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
            cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();
}

fn ensure_app_log_loaded(state_ref: &Rc<RefCell<LogPanelState>>, cx: &mut App) {
    let current_revision = app_log::revision();
    let (filter, key) = {
        let mut state = state_ref.borrow_mut();
        let filter = state.app_log_filter;
        let key = (current_revision, filter);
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
        (filter, key)
    };
    let state_clone = Rc::clone(state_ref);
    cx.spawn(async move |cx| {
        let built = cx
            .background_executor()
            .spawn(async move { build_app_log_cache(current_revision, filter) })
            .await;
        let should_notify = {
            let mut state = state_clone.borrow_mut();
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
            cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();
}

fn ensure_reflog_loaded(
    state_ref: &Rc<RefCell<LogPanelState>>,
    active_repo: Option<&ActiveRepoInfo>,
    router: &Rc<dyn BackendRouter>,
    force: bool,
    cx: &mut App,
) {
    let Some(repo) = active_repo else {
        let mut state = state_ref.borrow_mut();
        state.reflog_entries.clear();
        state.reflog_error = None;
        state.reflog_loading = false;
        state.reflog_loaded_scope = None;
        return;
    };
    let Some(context) = repo.repo_context.clone() else {
        return;
    };
    let Some(bundle) = router.resolve(&repo.origin) else {
        return;
    };
    let scope = (repo.origin.clone(), repo.worktree_path.clone());
    {
        let mut state = state_ref.borrow_mut();
        if !force && (state.reflog_loading || state.reflog_loaded_scope.as_ref() == Some(&scope)) {
            return;
        }
        state.reflog_loading = true;
        state.reflog_error = None;
        state.reflog_loaded_scope = Some(scope.clone());
    }
    let state_clone = Rc::clone(state_ref);
    cx.spawn(async move |cx| {
        let result = bundle.advanced.load_reflog(context, 100).await;
        if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
            let mut state = state_clone.borrow_mut();
            if state.reflog_loaded_scope.as_ref() == Some(&scope) {
                state.reflog_loading = false;
            }
            return;
        }
        {
            let mut state = state_clone.borrow_mut();
            if state.reflog_loaded_scope.as_ref() != Some(&scope) {
                return;
            }
            state.reflog_loading = false;
            match result {
                Ok(entries) => {
                    state.reflog_entries = entries;
                    state.reflog_error = None;
                }
                Err(err) => {
                    state.reflog_error = Some(err.to_string());
                }
            }
        }
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}

fn recover_reflog_entry(
    state_ref: Rc<RefCell<LogPanelState>>,
    repo: ActiveRepoInfo,
    router: Rc<dyn BackendRouter>,
    services: ServiceRegistryView,
    oid: [u8; 20],
    action: ReflogRecoveryAction,
    cx: &mut App,
) {
    let Some(context) = repo.repo_context.clone() else {
        return;
    };
    let Some(bundle) = router.resolve(&repo.origin) else {
        return;
    };
    let oid_hex = githunk_core::oid_hex(&oid);
    cx.spawn(async move |cx| {
        let result = match action {
            ReflogRecoveryAction::Checkout => bundle.write.checkout_commit(context, oid_hex).await,
            ReflogRecoveryAction::CreateBranch(name) => {
                bundle.write.create_branch(context, name, oid_hex).await
            }
            ReflogRecoveryAction::ResetMixed => {
                bundle
                    .advanced
                    .reset_commit(context, oid_hex, githunk_core::ResetMode::Mixed)
                    .await
            }
        };
        if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
            return;
        }
        cx.update(|cx| {
            {
                let mut state = state_ref.borrow_mut();
                match result {
                    Ok(()) => {
                        state.reflog_error = None;
                        state.reflog_loaded_scope = None;
                    }
                    Err(err) => {
                        state.reflog_error = Some(err.to_string());
                    }
                }
            }
            if let Some(nav) = services.get::<ShellNavigatorKey>() {
                nav.0.refresh_active_repository(cx);
            }
            let reload = {
                let state = state_ref.borrow();
                state.visible && state.active_tab_id == LOG_PANEL_REFLOG_TAB_ID
            };
            if reload {
                ensure_reflog_loaded(&state_ref, Some(&repo), &router, true, cx);
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

fn release_hidden_caches(state_ref: &Rc<RefCell<LogPanelState>>) {
    let mut state = state_ref.borrow_mut();
    state.repo_log_cache = None;
    state.repo_log_loading_key = None;
    state.app_log_cache = None;
    state.app_log_loading_key = None;
    oplog::release_disk_cache();
}

/// Built-in [`WorkbenchPlugin`] unifying AppLog, RepoLog, and Reflog bottom
/// panel views and commands.
pub struct LogPanelPlugin {
    state: Rc<RefCell<LogPanelState>>,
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
            state: Rc::new(RefCell::new(LogPanelState::default())),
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
            .with_default_keybinding(
                KeybindingSpec::new("cmd-j", KeybindingContext::Global)
                    .with_non_macos("ctrl-j"),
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
        Ok(())
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        let state_repo = Rc::clone(&self.state);
        registrar.register_view(
            ViewContribution::new(
                LOG_PANEL_REPO_LOG_TAB_ID,
                ViewSlot::BottomPanelTab,
                rust_i18n::t!("log_panel.tab_repo").into_owned(),
                IconName::FolderGit2,
                Rc::new(move |ctx, _window, cx| {
                    let has_repo = ctx.active_repo.is_some();
                    let directories = ctx
                        .active_repo
                        .as_ref()
                        .map(ActiveRepoInfo::all_worktree_paths)
                        .unwrap_or_default();
                    if has_repo {
                        ensure_repo_log_loaded(&state_repo, directories.clone(), cx);
                    }
                    let colors = cx.theme().colors;
                    let mono_font_family = cx.theme().mono_font_family.clone();
                    let host = Arc::clone(ctx.host);
                    let state_filter = Rc::clone(&state_repo);
                    let dirs_filter = directories.clone();
                    let state_toggle = Rc::clone(&state_repo);
                    let state_clear = Rc::clone(&state_repo);
                    let mut state = state_repo.borrow_mut();
                    let state_ref = &mut *state;
                    render_repo_log_view(
                        has_repo,
                        directories,
                        state_ref.repo_log_errors_only,
                        state_ref.repo_log_expanded_entry,
                        &state_ref.repo_log_scroll,
                        &mut state_ref.repo_log_last_revision,
                        &mut state_ref.repo_log_cache,
                        colors,
                        mono_font_family,
                        Rc::new(move |errors_only, cx| {
                            state_filter.borrow_mut().repo_log_errors_only = errors_only;
                            ensure_repo_log_loaded(&state_filter, dirs_filter.clone(), cx);
                            cx.refresh_windows();
                        }),
                        Rc::new(move |entry_id, cx| {
                            let mut state = state_toggle.borrow_mut();
                            if state.repo_log_expanded_entry == Some(entry_id) {
                                state.repo_log_expanded_entry = None;
                            } else {
                                state.repo_log_expanded_entry = Some(entry_id);
                            }
                            cx.refresh_windows();
                        }),
                        Rc::new(move |dirs, cx| {
                            {
                                let mut state = state_clear.borrow_mut();
                                state.repo_log_expanded_entry = None;
                                state.repo_log_cache = None;
                                state.repo_log_loading_key = None;
                            }
                            ensure_repo_log_loaded(&state_clear, dirs, cx);
                            cx.refresh_windows();
                        }),
                        Rc::new(move |dir| {
                            let _ = host.open_path_default(dir);
                        }),
                    )
                }),
            )
            .with_localized_title(LocalizedText::bilingual("Repo Log", "仓库日志"))
            .with_debug_selector("bottom-panel-tab-repo")
            .with_visibility(|ctx| ctx.active_repo.is_some())
            .with_order(20),
        );

        let state_reflog = Rc::clone(&self.state);
        registrar.register_view(
            ViewContribution::new(
                LOG_PANEL_REFLOG_TAB_ID,
                ViewSlot::BottomPanelTab,
                rust_i18n::t!("reflog.button").into_owned(),
                IconName::Clock,
                Rc::new(move |ctx, _window, cx| {
                    ensure_reflog_loaded(
                        &state_reflog,
                        ctx.active_repo.as_ref(),
                        ctx.router,
                        false,
                        cx,
                    );
                    let colors = cx.theme().colors;
                    let mono_font_family = cx.theme().mono_font_family.clone();
                    let active_repo = ctx.active_repo.clone();
                    let router_refresh = Rc::clone(ctx.router);
                    let state_refresh = Rc::clone(&state_reflog);
                    let repo_refresh = active_repo.clone();
                    let router_action = Rc::clone(ctx.router);
                    let services_action = ctx.services.clone();
                    let state_action = Rc::clone(&state_reflog);
                    let repo_action = active_repo.clone();
                    let state = state_reflog.borrow();
                    render_reflog_view(
                        active_repo.is_some(),
                        &state.reflog_entries,
                        state.reflog_loading,
                        state.reflog_error.as_deref(),
                        state.reflog_scroll.clone(),
                        Rc::new(move |cx| {
                            ensure_reflog_loaded(
                                &state_refresh,
                                repo_refresh.as_ref(),
                                &router_refresh,
                                true,
                                cx,
                            );
                        }),
                        Rc::new(move |oid, action, cx| {
                            if let Some(repo) = repo_action.clone() {
                                recover_reflog_entry(
                                    Rc::clone(&state_action),
                                    repo,
                                    Rc::clone(&router_action),
                                    services_action.clone(),
                                    oid,
                                    action,
                                    cx,
                                );
                            }
                        }),
                        colors,
                        mono_font_family,
                    )
                }),
            )
            .with_localized_title(LocalizedText::bilingual("Reflog", "Reflog"))
            .with_debug_selector("bottom-panel-tab-reflog")
            .with_visibility(|ctx| ctx.active_repo.is_some())
            .with_order(30),
        );

        let state_app = Rc::clone(&self.state);
        registrar.register_view(
            ViewContribution::new(
                LOG_PANEL_APP_LOG_TAB_ID,
                ViewSlot::BottomPanelTab,
                rust_i18n::t!("log_panel.tab_app").into_owned(),
                IconName::List,
                Rc::new(move |ctx, _window, cx| {
                    ensure_app_log_loaded(&state_app, cx);
                    let colors = cx.theme().colors;
                    let host = Arc::clone(ctx.host);
                    let state_filter = Rc::clone(&state_app);
                    let state_clear = Rc::clone(&state_app);
                    let mut state = state_app.borrow_mut();
                    let state_ref = &mut *state;
                    render_app_log_view(
                        state_ref.app_log_filter,
                        &state_ref.app_log_scroll,
                        &mut state_ref.app_log_last_revision,
                        &mut state_ref.app_log_cache,
                        colors,
                        Rc::new(move |filter, cx| {
                            state_filter.borrow_mut().app_log_filter = filter;
                            ensure_app_log_loaded(&state_filter, cx);
                            cx.refresh_windows();
                        }),
                        Rc::new(move |cx| {
                            app_log::clear();
                            {
                                let mut state = state_clear.borrow_mut();
                                state.app_log_last_revision = app_log::revision();
                                state.app_log_cache = None;
                                state.app_log_loading_key = None;
                            }
                            ensure_app_log_loaded(&state_clear, cx);
                            cx.refresh_windows();
                        }),
                        Rc::new(move |dir| {
                            let _ = host.open_path_default(dir);
                        }),
                    )
                }),
            )
            .with_localized_title(LocalizedText::bilingual("App Log", "应用日志"))
            .with_debug_selector("bottom-panel-tab-app")
            .with_order(40),
        );

        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<LogTogglePanelCommand>(
                LocalizedText::bilingual("View", "视图"),
                LocalizedText::bilingual("Toggle Console", "切换控制台"),
            )
            .with_default_keybinding(
                KeybindingSpec::new("cmd-j", KeybindingContext::Global)
                    .with_non_macos("ctrl-j"),
            ),
        );

        Ok(())
    }

    fn on_event(&self, event: &WorkbenchEvent, ctx: &PluginContext, cx: &mut App) {
        match event {
            WorkbenchEvent::BottomPanelVisibilityChanged {
                visible,
                active_tab_id,
                ..
            } => {
                {
                    let mut state = self.state.borrow_mut();
                    state.visible = *visible;
                    state.active_tab_id = active_tab_id.clone();
                }
                if !*visible {
                    release_hidden_caches(&self.state);
                    return;
                }
                match active_tab_id.as_str() {
                    LOG_PANEL_REPO_LOG_TAB_ID => {
                        {
                            let mut state = self.state.borrow_mut();
                            state.app_log_cache = None;
                            state.app_log_loading_key = None;
                        }
                        if let Some(repo) = ctx.active_repo.as_ref() {
                            ensure_repo_log_loaded(&self.state, repo.all_worktree_paths(), cx);
                        }
                    }
                    LOG_PANEL_APP_LOG_TAB_ID => {
                        {
                            let mut state = self.state.borrow_mut();
                            state.repo_log_cache = None;
                            state.repo_log_loading_key = None;
                        }
                        ensure_app_log_loaded(&self.state, cx);
                    }
                    LOG_PANEL_REFLOG_TAB_ID => {
                        release_hidden_caches(&self.state);
                        ensure_reflog_loaded(
                            &self.state,
                            ctx.active_repo.as_ref(),
                            &ctx.router,
                            false,
                            cx,
                        );
                    }
                    _ => {
                        release_hidden_caches(&self.state);
                    }
                }
            }
            WorkbenchEvent::BottomPanelClosed { has_active_repo } => {
                {
                    let mut state = self.state.borrow_mut();
                    state.visible = false;
                    if *has_active_repo {
                        state.repo_log_expanded_entry = None;
                        state.repo_log_last_revision = 0;
                    }
                    state.app_log_last_revision = 0;
                }
                release_hidden_caches(&self.state);
            }
            WorkbenchEvent::DiskLogsCleared => {
                let mut state = self.state.borrow_mut();
                state.repo_log_expanded_entry = None;
                state.repo_log_last_revision = 0;
                state.app_log_last_revision = 0;
                state.repo_log_cache = None;
                state.repo_log_loading_key = None;
                state.app_log_cache = None;
                state.app_log_loading_key = None;
            }
            WorkbenchEvent::GitOperationCompleted { kind } => {
                if *kind == GitOperationKind::OperationFailed
                    && let Some(repo) = ctx.active_repo.as_ref()
                {
                    let directories = repo.all_worktree_paths();
                    let entries = oplog::entries_for_directories(&directories);
                    let failed_entry_id = entries
                        .iter()
                        .rev()
                        .find(|entry| {
                            matches!(
                                entry.kind,
                                oplog::OpLogKind::Command {
                                    running: false,
                                    succeeded: false,
                                    ..
                                }
                            )
                        })
                        .or_else(|| entries.last())
                        .map(|entry| entry.id);
                    if let Some(entry_id) = failed_entry_id {
                        self.state.borrow_mut().repo_log_expanded_entry = Some(entry_id);
                    }
                    if let Some(panel_nav) =
                        ctx.services
                            .get::<githunk_shell_services::BuiltinPanelNavigatorKey>()
                    {
                        panel_nav
                            .0
                            .open_bottom_panel_tab(LOG_PANEL_REPO_LOG_TAB_ID, cx);
                    }
                }
                let reload_reflog = {
                    let mut state = self.state.borrow_mut();
                    state.reflog_loaded_scope = None;
                    state.visible && state.active_tab_id == LOG_PANEL_REFLOG_TAB_ID
                };
                if reload_reflog {
                    ensure_reflog_loaded(
                        &self.state,
                        ctx.active_repo.as_ref(),
                        &ctx.router,
                        true,
                        cx,
                    );
                }
            }
            WorkbenchEvent::TabActivated { .. }
            | WorkbenchEvent::RepoHistoryLoaded { .. }
            | WorkbenchEvent::Committed { .. }
            | WorkbenchEvent::Pulled { .. } => {
                let reload_reflog = {
                    let mut state = self.state.borrow_mut();
                    state.reflog_loaded_scope = None;
                    state.visible && state.active_tab_id == LOG_PANEL_REFLOG_TAB_ID
                };
                if reload_reflog {
                    ensure_reflog_loaded(
                        &self.state,
                        ctx.active_repo.as_ref(),
                        &ctx.router,
                        true,
                        cx,
                    );
                }
            }
            WorkbenchEvent::RepositoryTabClosed {
                remaining_tab_ids, ..
            } if remaining_tab_ids.is_empty() => {
                let mut state = self.state.borrow_mut();
                state.reflog_entries.clear();
                state.reflog_error = None;
                state.reflog_loading = false;
                state.reflog_loaded_scope = None;
            }
            _ => {}
        }
    }

    fn on_deactivate(&self, _cx: &mut App) {
        release_hidden_caches(&self.state);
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
