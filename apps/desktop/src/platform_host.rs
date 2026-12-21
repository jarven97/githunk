use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_platform::{
    AppHost, CliInstallSummary, ExternalAppCategory, ExternalAppDescriptor, ExternalAppsSnapshot,
    HostCapabilities, PlatformError,
};

/// Static CLI subcommands contributed by desktop plugins, collected before
/// GPUI/Cocoa initialization so `--help` and subcommand parsing stay instant.
pub(crate) fn desktop_cli_commands() -> Vec<githunk_workbench::CliCommandSpec> {
    #[cfg(feature = "plugin-git-cli")]
    {
        githunk_workbench::GIT_CLI_COMMANDS.to_vec()
    }
    #[cfg(not(feature = "plugin-git-cli"))]
    {
        Vec::new()
    }
}

fn default_activity_cache_dir() -> PathBuf {
    #[cfg(feature = "plugin-activity")]
    {
        githunk_activity::cache::default_activity_cache_dir()
    }
    #[cfg(not(feature = "plugin-activity"))]
    {
        crate::settings::default_path()
            .parent()
            .map(|dir| dir.join("activity-cache"))
            .unwrap_or_else(|| std::env::temp_dir().join("githunk-activity-cache"))
    }
}

fn default_reviews_dir() -> PathBuf {
    #[cfg(feature = "plugin-review")]
    {
        githunk_plugin_review_api::default_reviews_dir()
    }
    #[cfg(not(feature = "plugin-review"))]
    {
        crate::settings::default_path()
            .parent()
            .map(|dir| dir.join("reviews"))
            .unwrap_or_else(|| std::env::temp_dir().join("githunk-reviews"))
    }
}

pub(crate) fn load_startup_config() -> crate::app::StartupConfig {
    if cfg!(test) {
        return crate::app::StartupConfig {
            settings: crate::settings::AppSettings::default(),
            workspaces: crate::workspaces::WorkspaceStore::default(),
            keymap: crate::keymap::KeymapStore::default(),
        };
    }
    crate::app::StartupConfig {
        settings: crate::settings::AppSettings::load(&crate::settings::default_path()),
        workspaces: crate::workspaces::load(&crate::workspaces::default_path()),
        keymap: crate::keymap::KeymapStore::load(&crate::keymap::default_path()),
    }
}

pub(crate) fn desktop_platform_callbacks(
    local_service: Rc<githunk_git_core::LocalAsyncGitService>,
) -> githunk_ui::ShellPlatformCallbacks {
    #[cfg(windows)]
    let on_warmup_environment = {
        let _ = &local_service;
        None
    };
    #[cfg(not(windows))]
    let on_warmup_environment = (!cfg!(test)).then(|| {
        let local_service = Rc::clone(&local_service);
        let warmup: githunk_ui::WarmupEnvironmentCallback = Rc::new(move |on_ready, cx| {
            let shell = std::env::var_os("SHELL")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/bin/sh"));
            local_service.set_cli(githunk_git_core::GitCli::with_environment(
                githunk_git_core::fallback_shell_environment(),
            ));
            on_ready(cx);

            let local_service_for_update = Rc::clone(&local_service);
            let started = std::time::Instant::now();
            cx.spawn(async move |cx| {
                let shell_for_capture = shell.clone();
                let rx = githunk_executor::GitExecutor::global()
                    .spawn_oneshot(githunk_executor::GitExecutorPool::RepoLoad, move || {
                        githunk_git_core::capture_login_shell_environment(&shell_for_capture)
                    });
                let Ok(environment) = rx.await else {
                    return;
                };
                match environment {
                    Ok(environment) => {
                        crate::app_log::timed(
                            "env",
                            "shell-env-capture",
                            shell.display().to_string(),
                            started,
                        );
                        cx.update(|cx| {
                            local_service_for_update
                                .set_cli(githunk_git_core::GitCli::with_environment(environment));
                            on_ready(cx);
                        });
                    }
                    Err(error) => {
                        crate::app_log::timed_level(
                            crate::app_log::AppLogLevel::Warn,
                            "env",
                            "shell-env-capture",
                            format!("{}: {error}", shell.display()),
                            started,
                        );
                        log::warn!("Could not capture login shell environment: {error}");
                    }
                }
            })
            .detach();
        });
        warmup
    });

    githunk_ui::ShellPlatformCallbacks {
        on_sync_recent_repos: Rc::new(|recent_paths, aliases, active_repo, cx| {
            let recent_paths = recent_paths.to_vec();
            let aliases: HashMap<PathBuf, String> = aliases.clone();
            #[cfg(target_os = "macos")]
            let active_repo = active_repo.map(Path::to_path_buf);
            #[cfg(not(target_os = "macos"))]
            let _ = active_repo;
            cx.defer(move |cx| {
                crate::tray::refresh_with_aliases(&recent_paths, &aliases, cx);
                crate::dock::refresh_with_aliases(&recent_paths, &aliases, cx);
                #[cfg(target_os = "macos")]
                if let Some(path) = active_repo {
                    cx.add_recent_document(&path);
                }
            });
        }),
        on_refresh_native_menus: Rc::new(|recent_paths, cx| {
            let recent_paths = recent_paths.to_vec();
            cx.defer(move |cx| {
                crate::tray::refresh_with_recent(&recent_paths, cx);
                crate::dock::refresh_with_aliases(&recent_paths, &HashMap::new(), cx);
            });
        }),
        on_update_global_hotkey: Rc::new(crate::global_hotkey::update),
        on_warmup_environment,
        on_save_settings_json: None,
        on_save_keymap_json: None,
        ..Default::default()
    }
}

pub(crate) fn new_desktop_app(
    startup: crate::app::StartupConfig,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<crate::GitHunk>,
) -> crate::GitHunk {
    githunk_ui::set_commit_body_loader_hook(githunk_git_core::load_commit_body);
    let paths = if cfg!(test) {
        static NEXT_TEST_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT_TEST_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let base =
            std::env::temp_dir().join(format!("githunk-app-test-{}-{id}", std::process::id()));
        crate::app::AppBootstrapPaths {
            activity_cache_dir: base.join("activity-cache"),
            reviews_dir: base.join("reviews"),
            settings_path: None,
            keymap_path: None,
            workspaces_path: None,
        }
    } else {
        crate::app::AppBootstrapPaths {
            activity_cache_dir: default_activity_cache_dir(),
            reviews_dir: default_reviews_dir(),
            settings_path: Some(crate::settings::default_path()),
            keymap_path: Some(crate::keymap::default_path()),
            workspaces_path: Some(crate::workspaces::default_path()),
        }
    };

    let settings_store_path = paths
        .settings_path
        .clone()
        .unwrap_or_else(|| paths.activity_cache_dir.with_file_name("settings.json"));
    let keymap_store_path = paths
        .keymap_path
        .clone()
        .unwrap_or_else(|| paths.activity_cache_dir.with_file_name("keymap.json"));
    let workspaces_store_path = paths
        .workspaces_path
        .clone()
        .unwrap_or_else(|| settings_store_path.with_file_name("workspaces.json"));
    #[cfg(feature = "plugin-review")]
    let review_ledger_store =
        githunk_plugin_review_api::LocalReviewStore::new(paths.reviews_dir.clone());

    struct DesktopBackendParts {
        delivery_runner: Option<githunk_backend::AsyncDeliveryRunner>,
        local_git_service: Rc<githunk_git_core::LocalAsyncGitService>,
        #[cfg(feature = "plugin-review")]
        review_store: Rc<dyn githunk_plugin_review_api::AsyncReviewStore>,
        persistence_store: Rc<dyn githunk_backend::AsyncPersistenceStore>,
    }

    #[cfg(test)]
    let parts = {
        let bg = cx.background_executor().clone();
        let runner: githunk_backend::AsyncDeliveryRunner = Arc::new(move |deliver| {
            bg.spawn(async move {
                deliver();
            })
            .detach();
        });
        DesktopBackendParts {
            delivery_runner: Some(Arc::clone(&runner)),
            local_git_service: Rc::new(githunk_git_core::LocalAsyncGitService::with_runner(
                githunk_git_core::GitCli::default(),
                Arc::clone(&runner),
            )),
            #[cfg(feature = "plugin-review")]
            review_store: Rc::new(
                githunk_plugin_review_api::LocalAsyncReviewStore::with_runner(
                    review_ledger_store,
                    Arc::clone(&runner),
                ),
            ),
            persistence_store: Rc::new(
                githunk_backend::local_stores::LocalFileAsyncPersistenceStore::with_runner(
                    settings_store_path,
                    keymap_store_path,
                    workspaces_store_path,
                    runner,
                ),
            ),
        }
    };
    #[cfg(not(test))]
    let parts = DesktopBackendParts {
        delivery_runner: None,
        local_git_service: Rc::new(githunk_git_core::LocalAsyncGitService::new(
            githunk_git_core::GitCli::default(),
        )),
        #[cfg(feature = "plugin-review")]
        review_store: Rc::new(githunk_plugin_review_api::LocalAsyncReviewStore::new(
            review_ledger_store,
        )),
        persistence_store: Rc::new(
            githunk_backend::local_stores::LocalFileAsyncPersistenceStore::new(
                settings_store_path,
                keymap_store_path,
                workspaces_store_path,
            ),
        ),
    };

    let activity: Option<Rc<dyn githunk_backend::AsyncActivityBackend>> =
        Some(parts.local_git_service.activity_backend());
    let platform_callbacks = desktop_platform_callbacks(Rc::clone(&parts.local_git_service));
    let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
        githunk_backend::CompositeBackendRouter::new(githunk_core::RepoOrigin::Local)
            .with_provider(Rc::new(githunk_backend::StaticOriginBackendProvider::new(
                "local",
                Rc::clone(&parts.local_git_service).into_bundle(),
                githunk_backend::OriginConnectionState::Local,
            ))),
    );
    let services = githunk_backend::AppServices {
        router,
        persistence: parts.persistence_store,
        activity,
        terminal: None,
    };
    let host: Arc<dyn AppHost> = Arc::new(DesktopAppHost);
    let app = crate::GitHunk::new_with_services(
        startup,
        paths,
        services,
        host,
        platform_callbacks,
        window,
        cx,
    );

    #[cfg(feature = "plugin-pet")]
    let app = app.with_plugin(Rc::new(githunk_pet::PetPlugin::new()));

    #[cfg(feature = "plugin-activity")]
    let app = app.with_plugin(Rc::new(githunk_activity::ActivityPlugin::new()));

    #[cfg(feature = "plugin-terminal")]
    let app = app.with_plugin(Rc::new(
        githunk_terminal::TerminalPlugin::new()
            .with_backend_factory(Rc::new(crate::terminal_pty::PtyTerminalFactory)),
    ));

    #[cfg(feature = "plugin-log-panel")]
    let app = app.with_plugin(Rc::new(githunk_workbench::LogPanelPlugin::new()));

    #[cfg(feature = "plugin-git-cli")]
    let app = app.with_plugin(Rc::new(githunk_workbench::GitCliPlugin));

    #[cfg(feature = "plugin-review")]
    let app = app.with_plugin(Rc::new(githunk_plugin_review_ui::ReviewPlugin::new(
        parts.review_store,
    )));

    #[cfg(feature = "plugin-remote")]
    let app = app.with_plugin(Rc::new(githunk_plugin_remote_ui::SshRemotePlugin::new(
        parts.delivery_runner,
    )));
    #[cfg(not(feature = "plugin-remote"))]
    let _ = parts.delivery_runner;

    #[cfg(any(feature = "plugin-github", feature = "plugin-gitlab"))]
    let app = {
        let forge = githunk_plugin_forge_ui::ForgePlugin::new();
        #[cfg(feature = "plugin-github")]
        let forge = forge.with_provider(Rc::new(
            githunk_plugin_forge_github::GitHubForgeProvider::new(),
        ));
        #[cfg(feature = "plugin-gitlab")]
        let forge = forge.with_provider(Rc::new(
            githunk_plugin_forge_gitlab::GitLabForgeProvider::new(),
        ));
        app.with_plugin(Rc::new(forge))
    };

    app
}

/// Desktop implementation of [`AppHost`] backed by native OS integrations.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DesktopAppHost;

impl AppHost for DesktopAppHost {
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::desktop()
    }

    fn normalize_path(&self, path: &Path) -> PathBuf {
        crate::workspaces::canonicalize_cached(path)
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

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        let spawn_result = std::process::Command::new("open")
            .arg("-R")
            .arg("--")
            .arg(path)
            .spawn();
        #[cfg(target_os = "windows")]
        let spawn_result = std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let spawn_result = {
            let target = path.parent().unwrap_or(path);
            std::process::Command::new("xdg-open").arg(target).spawn()
        };
        spawn_result
            .map(|_| ())
            .map_err(|err| PlatformError::Failed(err.to_string()))
    }

    fn open_path_default(&self, path: &Path) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        let spawn_result = std::process::Command::new("open")
            .arg("--")
            .arg(path)
            .spawn();
        #[cfg(target_os = "windows")]
        let spawn_result = std::process::Command::new("rundll32.exe")
            .arg("shell32.dll,ShellExec_RunDLL")
            .arg(path)
            .spawn();
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let spawn_result = std::process::Command::new("xdg-open").arg(path).spawn();
        spawn_result
            .map(|_| ())
            .map_err(|err| PlatformError::Failed(err.to_string()))
    }

    fn open_in_external_app(&self, app_id: Option<&str>, path: &Path) -> Result<(), PlatformError> {
        let target = githunk_external_apps::resolve_selected_app(app_id);
        githunk_external_apps::open_path_in_app(&target, path)
            .map_err(|err| PlatformError::Failed(err.to_string()))
    }

    fn default_export_dir(&self) -> Option<PathBuf> {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .filter(|dir| dir.is_dir());
        if let Some(ref home_dir) = home {
            let downloads = home_dir.join("Downloads");
            if downloads.is_dir() {
                return Some(downloads);
            }
        }
        Some(home.unwrap_or_else(std::env::temp_dir))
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

    fn default_config_dir(&self) -> Option<PathBuf> {
        crate::settings::default_path()
            .parent()
            .map(Path::to_path_buf)
    }

    fn default_cache_dir(&self) -> Option<PathBuf> {
        Some(default_activity_cache_dir())
    }

    fn set_autostart(&self, enabled: bool, silent: bool) -> Result<(), PlatformError> {
        crate::autostart::apply(enabled, silent).map_err(PlatformError::Failed)
    }

    fn set_global_hotkey_paused(&self, paused: bool) {
        crate::global_hotkey::set_paused(paused);
    }

    fn external_apps_snapshot(
        &self,
        preferred_id: Option<&str>,
        allow_blocking: bool,
    ) -> ExternalAppsSnapshot {
        let to_descriptor =
            |app: &githunk_external_apps::DetectedExternalApp| ExternalAppDescriptor {
                id: app.id,
                default_label: app.default_label.to_owned(),
                category: match app.kind {
                    githunk_external_apps::ExternalAppKind::Editor => ExternalAppCategory::Editor,
                    githunk_external_apps::ExternalAppKind::FileManager => {
                        ExternalAppCategory::FileManager
                    }
                    githunk_external_apps::ExternalAppKind::Terminal => {
                        ExternalAppCategory::Terminal
                    }
                },
                cached_icon_path: app.cached_icon_path_if_ready(),
            };
        let selected = if allow_blocking {
            githunk_external_apps::resolve_selected_app(preferred_id)
        } else {
            githunk_external_apps::resolve_selected_app_nonblocking(preferred_id)
        };
        let installed = githunk_external_apps::installed_apps()
            .iter()
            .map(to_descriptor)
            .collect();
        ExternalAppsSnapshot {
            selected: Some(to_descriptor(&selected)),
            installed,
        }
    }

    fn warm_external_apps_cache(&self) -> bool {
        let was_ready = githunk_external_apps::try_installed_apps().is_some();
        let extracted = githunk_external_apps::warm_icon_cache_sync();
        !was_ready || extracted
    }

    fn cli_install_status(&self) -> CliInstallSummary {
        match crate::cli::cli_install_status() {
            crate::cli::CliInstallStatus::Installed { target } => {
                CliInstallSummary::Installed { target }
            }
            crate::cli::CliInstallStatus::NotInstalled { target } => {
                CliInstallSummary::NotInstalled { target }
            }
            crate::cli::CliInstallStatus::Conflict { target, existing } => {
                CliInstallSummary::Conflict { target, existing }
            }
        }
    }

    fn install_cli(&self) -> Result<String, PlatformError> {
        crate::cli::install_cli()
            .map(|path| path.display().to_string())
            .map_err(PlatformError::Failed)
    }

    fn uninstall_cli(&self) -> Result<String, PlatformError> {
        crate::cli::uninstall_cli()
            .map(|path| path.display().to_string())
            .map_err(PlatformError::Failed)
    }

    fn open_url(&self, url: &str) -> Result<(), PlatformError> {
        let safe_url = validate_external_url(url)?;
        #[cfg(target_os = "macos")]
        let spawn_result = std::process::Command::new("open")
            .arg("--")
            .arg(safe_url)
            .spawn();
        #[cfg(target_os = "windows")]
        let spawn_result = std::process::Command::new("rundll32.exe")
            .arg("url.dll,FileProtocolHandler")
            .arg(safe_url)
            .spawn();
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let spawn_result = std::process::Command::new("xdg-open").arg(safe_url).spawn();
        spawn_result
            .map(|_| ())
            .map_err(|err| PlatformError::Failed(err.to_string()))
    }

    fn get_secret(&self, key: &str) -> Result<Option<String>, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            const KEYCHAIN_SERVICE: &str = "dev.GitHunk.GitHunk";
            let output = std::process::Command::new("/usr/bin/security")
                .args([
                    "find-generic-password",
                    "-s",
                    KEYCHAIN_SERVICE,
                    "-a",
                    key,
                    "-w",
                ])
                .output()
                .map_err(|err| PlatformError::Failed(err.to_string()))?;
            if output.status.success() {
                let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                Ok((!value.is_empty()).then_some(value))
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                if stderr.contains("could not be found") || output.status.code() == Some(44) {
                    Ok(None)
                } else {
                    Err(PlatformError::Failed(stderr.trim().to_owned()))
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = key;
            Err(PlatformError::Unsupported)
        }
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            use std::io::Write as _;
            use std::process::Stdio;

            const KEYCHAIN_SERVICE: &str = "dev.GitHunk.GitHunk";
            let stdin_script = format_security_add_password_stdin(KEYCHAIN_SERVICE, key, value)?;
            let mut child = std::process::Command::new("/usr/bin/security")
                .arg("-i")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|err| PlatformError::Failed(err.to_string()))?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin
                    .write_all(stdin_script.as_bytes())
                    .map_err(|err| PlatformError::Failed(err.to_string()))?;
            }
            let output = child
                .wait_with_output()
                .map_err(|err| PlatformError::Failed(err.to_string()))?;
            if output.status.success() {
                Ok(())
            } else {
                Err(PlatformError::Failed(
                    String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                ))
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (key, value);
            Err(PlatformError::Unsupported)
        }
    }

    fn delete_secret(&self, key: &str) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            const KEYCHAIN_SERVICE: &str = "dev.GitHunk.GitHunk";
            let output = std::process::Command::new("/usr/bin/security")
                .args(["delete-generic-password", "-s", KEYCHAIN_SERVICE, "-a", key])
                .output()
                .map_err(|err| PlatformError::Failed(err.to_string()))?;
            if output.status.success() || output.status.code() == Some(44) {
                Ok(())
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                if stderr.contains("could not be found") {
                    Ok(())
                } else {
                    Err(PlatformError::Failed(stderr.trim().to_owned()))
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = key;
            Err(PlatformError::Unsupported)
        }
    }
}

/// Validates an external URL before handing it to the OS URL handler.
///
/// Only `http` and `https` schemes with a non-empty authority and zero control
/// or whitespace characters are permitted, preventing local file opening,
/// custom URI handler abuse, and shell metacharacter injection.
pub(crate) fn validate_external_url(raw: &str) -> Result<&str, PlatformError> {
    let url = raw.trim();
    if url.is_empty() {
        return Err(PlatformError::Failed(
            "external URL must not be empty".into(),
        ));
    }
    if url.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err(PlatformError::Failed(
            "external URL must not contain whitespace or control characters".into(),
        ));
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return Err(PlatformError::Failed(
            "external URL must use an explicit http or https scheme".into(),
        ));
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(PlatformError::Failed(format!(
            "unsupported external URL scheme '{scheme}'"
        )));
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return Err(PlatformError::Failed(
            "external URL must include a non-empty host".into(),
        ));
    }
    Ok(url)
}

/// Formats an interactive `/usr/bin/security -i` command line so secret values
/// are passed over stdin rather than process argv.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn format_security_add_password_stdin(
    service: &str,
    key: &str,
    value: &str,
) -> Result<String, PlatformError> {
    fn escape_security_arg(field: &str, s: &str) -> Result<String, PlatformError> {
        if s.chars().any(|ch| ch == '\0' || ch == '\r' || ch == '\n') {
            return Err(PlatformError::Failed(format!(
                "keychain {field} must not contain NUL or newline characters"
            )));
        }
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        for ch in s.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                other => out.push(other),
            }
        }
        out.push('"');
        Ok(out)
    }

    let svc = escape_security_arg("service", service)?;
    let acct = escape_security_arg("key", key)?;
    let secret = escape_security_arg("value", value)?;
    Ok(format!(
        "add-generic-password -U -s {svc} -a {acct} -w {secret}\n"
    ))
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn validate_external_url_allows_http_and_https_with_queries() {
        let https_url = [
            "https",
            "://example.invalid/org/repo/pull/42?tab=files&w=1#top",
        ]
        .concat();
        assert_eq!(validate_external_url(&https_url).unwrap(), https_url);

        let http_url = ["HTTP", "://localhost:8080/callback?code=abc"].concat();
        assert_eq!(validate_external_url(&http_url).unwrap(), http_url);
    }

    #[test]
    fn validate_external_url_rejects_dangerous_schemes_and_control_chars() {
        let file_url = ["file", ":///etc/passwd"].concat();
        assert!(validate_external_url(&file_url).is_err());
        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(validate_external_url("-a Calculator").is_err());
        assert!(validate_external_url("").is_err());
        let empty_host = ["https", ":///only-path"].concat();
        assert!(validate_external_url(&empty_host).is_err());
        let injected = ["https", "://example.invalid/a\ncalc.exe"].concat();
        assert!(validate_external_url(&injected).is_err());
        let spaced = ["https", "://example.invalid/a b"].concat();
        assert!(validate_external_url(&spaced).is_err());
    }

    #[test]
    fn format_security_stdin_escapes_quotes_and_rejects_newlines() {
        let script = format_security_add_password_stdin(
            "dev.GitHunk.GitHunk",
            "forge.github.token",
            r#"tok\"en"val"#,
        )
        .unwrap();
        assert!(script.starts_with("add-generic-password -U -s \"dev.GitHunk.GitHunk\" "));
        assert!(script.contains(r#"-w "tok\\\"en\"val""#));
        assert!(script.ends_with('\n'));

        assert!(
            format_security_add_password_stdin("svc", "key", "line1\nadd-generic-password")
                .is_err()
        );
        assert!(format_security_add_password_stdin("svc", "key\0", "val").is_err());
    }
}
