use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_backend::{
    AppServices, AsyncDeliveryRunner, AsyncPersistenceStore, BackendError, BackendRouter,
    BoxFuture, OriginConnectionState, RepoServiceBundle,
};
use githunk_core::RepoOrigin;
use githunk_git_core::GitCli;
use githunk_local_backend::LocalAsyncGitService;
use githunk_platform::{
    AppHost, CliInstallSummary, ExternalAppCategory, ExternalAppDescriptor, ExternalAppsSnapshot,
    HostCapabilities, PlatformError,
};

struct TestLocalRouter {
    local_bundle: Rc<RepoServiceBundle>,
}

impl TestLocalRouter {
    fn new(local_service: Rc<LocalAsyncGitService>) -> Self {
        Self {
            local_bundle: local_service.into_bundle(),
        }
    }
}

impl BackendRouter for TestLocalRouter {
    fn default_origin(&self) -> RepoOrigin {
        RepoOrigin::Local
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        origin.is_local().then(|| Rc::clone(&self.local_bundle))
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        if origin.is_local() {
            let bundle = Rc::clone(&self.local_bundle);
            Box::pin(async move { Ok(bundle) })
        } else {
            Box::pin(async move {
                Err(BackendError::Unsupported(format!(
                    "remote origin {} not connected in workbench test harness",
                    origin.connection_key()
                )))
            })
        }
    }

    fn disconnect(&self, _origin: &RepoOrigin) {}

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if origin.is_local() {
            OriginConnectionState::Local
        } else {
            OriginConnectionState::Disconnected
        }
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        vec![RepoOrigin::Local]
    }
}

pub(crate) fn load_startup_config() -> crate::shell::StartupConfig {
    crate::shell::StartupConfig {
        settings: crate::settings::AppSettings::default(),
        workspaces: crate::workspaces::WorkspaceStore::default(),
        keymap: crate::keymap::KeymapStore::default(),
    }
}

pub(crate) fn new_desktop_app(
    startup: crate::shell::StartupConfig,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<crate::AppShell>,
) -> crate::AppShell {
    githunk_ui::set_commit_body_loader_hook(githunk_git_core::load_commit_body);
    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(0);
    let id = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!("githunk-app-test-{}-{id}", std::process::id()));
    let paths = crate::shell::AppBootstrapPaths {
        activity_cache_dir: base.join("activity-cache"),
        reviews_dir: base.join("reviews"),
        settings_path: None,
        keymap_path: None,
        workspaces_path: None,
    };

    let settings_store_path = paths.activity_cache_dir.with_file_name("settings.json");
    let keymap_store_path = paths.activity_cache_dir.with_file_name("keymap.json");
    let workspaces_store_path = settings_store_path.with_file_name("workspaces.json");

    let bg = cx.background_executor().clone();
    let runner: AsyncDeliveryRunner = Arc::new(move |deliver| {
        bg.spawn(async move {
            deliver();
        })
        .detach();
    });
    let local_git_service = Rc::new(LocalAsyncGitService::with_runner(
        GitCli::default(),
        Arc::clone(&runner),
    ));
    let persistence_store: Rc<dyn AsyncPersistenceStore> = Rc::new(
        githunk_local_backend::local_stores::LocalFileAsyncPersistenceStore::with_runner(
            settings_store_path,
            keymap_store_path,
            workspaces_store_path,
            runner,
        ),
    );

    let activity: Option<Rc<dyn githunk_backend::AsyncActivityBackend>> =
        Some(local_git_service.activity_backend());
    let router = Rc::new(TestLocalRouter::new(local_git_service));
    let platform_callbacks = githunk_ui::ShellPlatformCallbacks::default();
    let services = AppServices {
        router,
        persistence: persistence_store,
        activity,
        terminal: None,
    };
    let host: Arc<dyn AppHost> = Arc::new(DesktopAppHost);
    let app = crate::AppShell::new_with_services(
        startup,
        paths,
        services,
        host,
        platform_callbacks,
        window,
        cx,
    );
    let mut app = app
        .with_plugin(Rc::new(githunk_activity::ActivityPlugin::new()))
        .with_plugin(Rc::new(githunk_plugin_log_panel::LogPanelPlugin::new()))
        .with_plugin(Rc::new(githunk_terminal::TerminalPlugin::new()));
    app.mount_plugins(cx);
    app
}

pub(crate) fn new_test_desktop_app(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<crate::AppShell>,
) -> crate::AppShell {
    new_desktop_app(load_startup_config(), window, cx)
}

/// Test [`AppHost`] providing local filesystem semantics for workbench integration tests.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DesktopAppHost;

impl AppHost for DesktopAppHost {
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::desktop()
    }

    fn normalize_path(&self, path: &Path) -> PathBuf {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }

    fn path_exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_non_empty_dir(&self, path: &Path) -> bool {
        std::fs::read_dir(path)
            .ok()
            .and_then(|mut entries| entries.next())
            .is_some()
    }

    fn home_dir(&self) -> Option<PathBuf> {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .filter(|dir| dir.is_dir())
    }

    fn reveal_in_file_manager(&self, _path: &Path) -> Result<(), PlatformError> {
        Ok(())
    }

    fn open_path_default(&self, _path: &Path) -> Result<(), PlatformError> {
        Ok(())
    }

    fn open_in_external_app(
        &self,
        _app_id: Option<&str>,
        _path: &Path,
    ) -> Result<(), PlatformError> {
        Ok(())
    }

    fn default_export_dir(&self) -> Option<PathBuf> {
        Some(std::env::temp_dir())
    }

    fn write_exported_file(&self, path: &Path, contents: &[u8]) -> Result<(), PlatformError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|err| PlatformError::Failed(err.to_string()))?;
        }
        std::fs::write(path, contents).map_err(|err| PlatformError::Failed(err.to_string()))
    }

    fn read_workspace_file(&self, root: &Path, rel_path: &Path) -> Result<Vec<u8>, PlatformError> {
        githunk_platform::read_workspace_file_native(root, rel_path)
    }

    fn write_workspace_file(
        &self,
        root: &Path,
        rel_path: &Path,
        contents: &[u8],
    ) -> Result<(), PlatformError> {
        githunk_platform::write_workspace_file_native(root, rel_path, contents)
    }

    fn default_config_dir(&self) -> Option<PathBuf> {
        None
    }

    fn default_cache_dir(&self) -> Option<PathBuf> {
        None
    }

    fn set_autostart(&self, _enabled: bool, _silent: bool) -> Result<(), PlatformError> {
        Ok(())
    }

    fn set_global_hotkey_paused(&self, _paused: bool) {}

    fn external_apps_snapshot(
        &self,
        _preferred_id: Option<&str>,
        _allow_blocking: bool,
    ) -> ExternalAppsSnapshot {
        let fallback = ExternalAppDescriptor {
            id: "file_manager",
            default_label: "Finder".to_owned(),
            category: ExternalAppCategory::FileManager,
            cached_icon_path: None,
        };
        ExternalAppsSnapshot {
            selected: Some(fallback.clone()),
            installed: vec![fallback],
        }
    }

    fn warm_external_apps_cache(&self) -> bool {
        false
    }

    fn cli_install_status(&self) -> CliInstallSummary {
        CliInstallSummary::NotInstalled {
            target: PathBuf::from("/usr/local/bin/githunk"),
        }
    }

    fn install_cli(&self) -> Result<String, PlatformError> {
        Err(PlatformError::Unsupported("test host".to_owned()))
    }

    fn uninstall_cli(&self) -> Result<String, PlatformError> {
        Err(PlatformError::Unsupported("test host".to_owned()))
    }
}
