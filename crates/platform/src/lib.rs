use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("storage I/O error: {0}")]
    Io(String),
    #[error("platform capability unsupported: {0}")]
    Unsupported(String),
    #[error("operation failed: {0}")]
    Failed(String),
}

/// Cross-platform host boundary encapsulating desktop OS integrations
/// (file pickers, external app launchers, notifications, autostart, global hotkeys,
/// and window chrome). Web/WASM and headless targets use [`NoopPlatformHost`].
pub trait PlatformHost: Send + Sync {
    fn is_desktop(&self) -> bool {
        false
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(format!(
            "reveal_in_file_manager({})",
            path.display()
        )))
    }

    fn open_in_external_app(&self, app_id: &str, path: &Path) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(format!(
            "open_in_external_app({app_id}, {})",
            path.display()
        )))
    }

    fn open_url(&self, url: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(format!("open_url({url})")))
    }

    fn notify(&self, _title: &str, _body: &str) -> Result<(), PlatformError> {
        Ok(())
    }

    fn default_config_dir(&self) -> Option<PathBuf> {
        None
    }

    fn default_cache_dir(&self) -> Option<PathBuf> {
        None
    }
}

/// Default no-op host used by Web/WASM, headless servers, and unit tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopPlatformHost;

impl PlatformHost for NoopPlatformHost {}

/// Persistence boundary for serialized application settings JSON.
pub trait SettingsStore: Send + Sync {
    fn load_raw(&self) -> Result<Option<Vec<u8>>, PlatformError>;
    fn save_raw(&self, bytes: &[u8]) -> Result<(), PlatformError>;
}

/// Persistence boundary for serialized workspace/session JSON.
pub trait WorkspaceStore: Send + Sync {
    fn load_raw(&self) -> Result<Option<Vec<u8>>, PlatformError>;
    fn save_raw(&self, bytes: &[u8]) -> Result<(), PlatformError>;
}

/// In-memory [`SettingsStore`] safe on all targets including `wasm32`.
#[derive(Clone, Debug, Default)]
pub struct MemorySettingsStore {
    data: Arc<Mutex<Option<Vec<u8>>>>,
}

impl MemorySettingsStore {
    pub fn new(initial: Option<Vec<u8>>) -> Self {
        Self {
            data: Arc::new(Mutex::new(initial)),
        }
    }
}

impl SettingsStore for MemorySettingsStore {
    fn load_raw(&self) -> Result<Option<Vec<u8>>, PlatformError> {
        Ok(self
            .data
            .lock()
            .map_err(|e| PlatformError::Failed(e.to_string()))?
            .clone())
    }

    fn save_raw(&self, bytes: &[u8]) -> Result<(), PlatformError> {
        *self
            .data
            .lock()
            .map_err(|e| PlatformError::Failed(e.to_string()))? = Some(bytes.to_vec());
        Ok(())
    }
}

/// In-memory [`WorkspaceStore`] safe on all targets including `wasm32`.
#[derive(Clone, Debug, Default)]
pub struct MemoryWorkspaceStore {
    data: Arc<Mutex<Option<Vec<u8>>>>,
}

impl MemoryWorkspaceStore {
    pub fn new(initial: Option<Vec<u8>>) -> Self {
        Self {
            data: Arc::new(Mutex::new(initial)),
        }
    }
}

impl WorkspaceStore for MemoryWorkspaceStore {
    fn load_raw(&self) -> Result<Option<Vec<u8>>, PlatformError> {
        Ok(self
            .data
            .lock()
            .map_err(|e| PlatformError::Failed(e.to_string()))?
            .clone())
    }

    fn save_raw(&self, bytes: &[u8]) -> Result<(), PlatformError> {
        *self
            .data
            .lock()
            .map_err(|e| PlatformError::Failed(e.to_string()))? = Some(bytes.to_vec());
        Ok(())
    }
}

#[cfg(not(target_family = "wasm"))]
mod local_fs {
    use std::fs;
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};

    use super::{PlatformError, SettingsStore, WorkspaceStore};

    fn read_optional_file(path: &Path) -> Result<Option<Vec<u8>>, PlatformError> {
        match fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
            Err(err) => Err(PlatformError::Io(format!("{}: {err}", path.display()))),
        }
    }

    pub(super) fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
        use std::io::Write as _;
        use std::sync::atomic::{AtomicU64, Ordering};

        static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|err| PlatformError::Io(format!("{}: {err}", parent.display())))?;
        }
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("githunk");
        let tmp = path.with_file_name(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));
        {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)
                .map_err(|err| PlatformError::Io(format!("{}: {err}", tmp.display())))?;
            file.write_all(bytes)
                .map_err(|err| PlatformError::Io(format!("{}: {err}", tmp.display())))?;
            file.sync_all()
                .map_err(|err| PlatformError::Io(format!("{}: {err}", tmp.display())))?;
        }
        #[cfg(not(target_os = "windows"))]
        {
            if let Err(err) = fs::rename(&tmp, path) {
                let _ = fs::remove_file(&tmp);
                return Err(PlatformError::Io(format!("{}: {err}", path.display())));
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Err(err) = fs::rename(&tmp, path) {
                if !path.exists() {
                    let _ = fs::remove_file(&tmp);
                    return Err(PlatformError::Io(format!("{}: {err}", path.display())));
                }
                let backup =
                    path.with_file_name(format!(".{file_name}.{}.{seq}.bak", std::process::id()));
                let _ = fs::remove_file(&backup);
                fs::rename(path, &backup)
                    .map_err(|e| PlatformError::Io(format!("{}: {e}", path.display())))?;
                match fs::rename(&tmp, path) {
                    Ok(()) => {
                        let _ = fs::remove_file(&backup);
                    }
                    Err(replace_err) => {
                        let _ = fs::rename(&backup, path);
                        let _ = fs::remove_file(&tmp);
                        return Err(PlatformError::Io(format!(
                            "{}: {replace_err}",
                            path.display()
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    #[derive(Clone, Debug)]
    pub struct LocalFileSettingsStore {
        path: PathBuf,
    }

    impl LocalFileSettingsStore {
        pub fn new(path: PathBuf) -> Self {
            Self { path }
        }

        pub fn path(&self) -> &Path {
            &self.path
        }
    }

    impl SettingsStore for LocalFileSettingsStore {
        fn load_raw(&self) -> Result<Option<Vec<u8>>, PlatformError> {
            read_optional_file(&self.path)
        }

        fn save_raw(&self, bytes: &[u8]) -> Result<(), PlatformError> {
            write_file_atomic(&self.path, bytes)
        }
    }

    #[derive(Clone, Debug)]
    pub struct LocalFileWorkspaceStore {
        path: PathBuf,
    }

    impl LocalFileWorkspaceStore {
        pub fn new(path: PathBuf) -> Self {
            Self { path }
        }

        pub fn path(&self) -> &Path {
            &self.path
        }
    }

    impl WorkspaceStore for LocalFileWorkspaceStore {
        fn load_raw(&self) -> Result<Option<Vec<u8>>, PlatformError> {
            read_optional_file(&self.path)
        }

        fn save_raw(&self, bytes: &[u8]) -> Result<(), PlatformError> {
            write_file_atomic(&self.path, bytes)
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub use local_fs::{LocalFileSettingsStore, LocalFileWorkspaceStore};

/// Atomically writes `bytes` to `path` via a sibling temporary file and rename.
pub fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(not(target_family = "wasm"))]
    {
        local_fs::write_file_atomic(path, bytes)
            .map_err(|error| std::io::Error::other(error.to_string()))
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = (path, bytes);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "atomic file writes are not supported on wasm32",
        ))
    }
}

/// Feature flags describing which native OS facilities are available on the
/// current host runtime (`apps/desktop` vs `apps/web` vs headless tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostCapabilities {
    pub is_desktop: bool,
    pub can_pick_local_paths: bool,
    pub can_open_in_external_app: bool,
    pub can_reveal_in_file_manager: bool,
    pub can_use_terminal: bool,
    pub can_install_cli: bool,
    pub can_use_global_hotkey: bool,
    pub can_autostart: bool,
    pub can_use_floating_pet: bool,
    pub can_check_updates: bool,
    pub can_connect_ssh: bool,
}

impl HostCapabilities {
    pub const fn desktop() -> Self {
        Self {
            is_desktop: true,
            can_pick_local_paths: true,
            can_open_in_external_app: true,
            can_reveal_in_file_manager: true,
            can_use_terminal: true,
            can_install_cli: true,
            can_use_global_hotkey: true,
            can_autostart: true,
            can_use_floating_pet: true,
            can_check_updates: true,
            can_connect_ssh: true,
        }
    }

    pub const fn web() -> Self {
        Self {
            is_desktop: false,
            can_pick_local_paths: false,
            can_open_in_external_app: false,
            can_reveal_in_file_manager: false,
            can_use_terminal: false,
            can_install_cli: false,
            can_use_global_hotkey: false,
            can_autostart: false,
            can_use_floating_pet: false,
            can_check_updates: false,
            can_connect_ssh: false,
        }
    }
}

/// Sentinel action ID used by Settings shortcut recorder when capturing
/// the system-wide global hotkey.
pub const GLOBAL_HOTKEY_RECORD_ACTION_ID: &str = "__global_hotkey__";

/// Host-agnostic summary of the `githunk` CLI symlink installation state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CliInstallSummary {
    #[default]
    NotSupported,
    NotInstalled {
        target: PathBuf,
    },
    Installed {
        target: PathBuf,
    },
    Conflict {
        target: PathBuf,
        existing: PathBuf,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalAppCategory {
    Editor,
    FileManager,
    Terminal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalAppDescriptor {
    pub id: &'static str,
    pub default_label: String,
    pub category: ExternalAppCategory,
    pub cached_icon_path: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalAppsSnapshot {
    pub selected: Option<ExternalAppDescriptor>,
    pub installed: Vec<ExternalAppDescriptor>,
}

/// Pure lexical path normalization (collapses `.` and `..` without touching
/// the local filesystem), safe on WASM and remote paths.
pub fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut stack: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match stack.last() {
                Some(Component::Normal(_)) => {
                    stack.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => stack.push(component),
            },
            other => stack.push(other),
        }
    }
    let mut out = PathBuf::new();
    for component in stack {
        out.push(component.as_os_str());
    }
    out
}

/// Unified host integration contract consumed by the shared `AppShell`.
///
/// Desktop injects native implementations (Finder/Explorer, external editors,
/// tray, global hotkeys, autostart, CLI installer, floating pet, updates);
/// Web and headless tests inject [`NoopAppHost`].
pub trait AppHost: Send + Sync {
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::default()
    }

    fn normalize_path(&self, path: &Path) -> PathBuf {
        normalize_lexical_path(path)
    }

    fn path_exists(&self, _path: &Path) -> bool {
        true
    }

    fn is_dir(&self, _path: &Path) -> bool {
        false
    }

    fn is_file(&self, _path: &Path) -> bool {
        false
    }

    fn is_non_empty_dir(&self, _path: &Path) -> bool {
        false
    }

    fn home_dir(&self) -> Option<PathBuf> {
        None
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(format!(
            "reveal_in_file_manager({})",
            path.display()
        )))
    }

    fn open_path_default(&self, path: &Path) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(format!(
            "open_path_default({})",
            path.display()
        )))
    }

    fn open_in_external_app(&self, app_id: Option<&str>, path: &Path) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(format!(
            "open_in_external_app({app_id:?}, {})",
            path.display()
        )))
    }

    fn default_export_dir(&self) -> Option<PathBuf> {
        None
    }

    fn write_exported_file(&self, path: &Path, contents: &[u8]) -> Result<(), PlatformError> {
        let _ = contents;
        Err(PlatformError::Unsupported(format!(
            "write_exported_file({})",
            path.display()
        )))
    }

    fn open_url(&self, url: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(format!("open_url({url})")))
    }

    fn notify(&self, _title: &str, _body: &str) {}

    fn default_config_dir(&self) -> Option<PathBuf> {
        None
    }

    fn default_cache_dir(&self) -> Option<PathBuf> {
        None
    }

    fn sync_tray_recent(&self, _recent_paths: &[PathBuf], _aliases: &HashMap<PathBuf, String>) {}

    fn sync_floating_pet(&self, _enabled: bool) {}

    fn apply_global_hotkey(&self, _accelerator: Option<&str>) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("apply_global_hotkey".to_owned()))
    }

    fn set_autostart(&self, _enabled: bool, _silent: bool) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("set_autostart".to_owned()))
    }

    fn set_global_hotkey_paused(&self, _paused: bool) {}

    fn is_autostart_enabled(&self) -> bool {
        false
    }

    fn external_apps_snapshot(
        &self,
        _preferred_id: Option<&str>,
        _allow_blocking: bool,
    ) -> ExternalAppsSnapshot {
        ExternalAppsSnapshot::default()
    }

    fn warm_external_apps_cache(&self) -> bool {
        false
    }

    fn cli_install_status(&self) -> CliInstallSummary {
        CliInstallSummary::NotSupported
    }

    fn install_cli(&self) -> Result<String, PlatformError> {
        Err(PlatformError::Unsupported("install_cli".to_owned()))
    }

    fn uninstall_cli(&self) -> Result<String, PlatformError> {
        Err(PlatformError::Unsupported("uninstall_cli".to_owned()))
    }

    fn check_for_updates(&self) {}

    /// Reads a sensitive credential (such as a Forge OAuth token) from the
    /// platform secret store (e.g. macOS Keychain / Windows Credential Manager).
    fn get_secret(&self, _key: &str) -> Result<Option<String>, PlatformError> {
        Ok(None)
    }

    /// Stores a sensitive credential in the platform secret store.
    fn set_secret(&self, key: &str, _value: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(format!("set_secret({key})")))
    }

    /// Deletes a sensitive credential from the platform secret store.
    fn delete_secret(&self, _key: &str) -> Result<(), PlatformError> {
        Ok(())
    }
}

/// Default no-op [`AppHost`] for Web/WASM and headless unit tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopAppHost;

impl AppHost for NoopAppHost {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_stores_round_trip() {
        let settings = MemorySettingsStore::default();
        assert_eq!(settings.load_raw().unwrap(), None);
        settings.save_raw(br#"{"theme":"dark"}"#).unwrap();
        assert_eq!(
            settings.load_raw().unwrap().as_deref(),
            Some(br#"{"theme":"dark"}"#.as_slice())
        );

        let workspaces = MemoryWorkspaceStore::default();
        assert_eq!(workspaces.load_raw().unwrap(), None);
        workspaces.save_raw(br#"{"repos":[]}"#).unwrap();
        assert_eq!(
            workspaces.load_raw().unwrap().as_deref(),
            Some(br#"{"repos":[]}"#.as_slice())
        );
    }

    #[test]
    fn noop_platform_host_reports_non_desktop() {
        let host = NoopPlatformHost;
        assert!(!host.is_desktop());
        assert!(host.open_url("https://example.com").is_err());
        assert!(host.notify("title", "body").is_ok());
    }

    #[test]
    fn noop_app_host_and_lexical_normalization_behave_predictably() {
        let host = NoopAppHost;
        let caps = host.capabilities();
        assert!(!caps.is_desktop);
        assert!(!caps.can_use_terminal);
        assert!(!caps.can_connect_ssh);
        assert_eq!(host.cli_install_status(), CliInstallSummary::NotSupported);
        assert!(!host.is_autostart_enabled());
        assert!(host.path_exists(Path::new("/remote/repo")));
        assert!(!host.is_dir(Path::new("/remote/repo")));
        assert_eq!(
            host.external_apps_snapshot(None, false),
            ExternalAppsSnapshot::default()
        );
        assert!(!host.warm_external_apps_cache());
        assert!(matches!(
            host.set_autostart(true, false),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            CliInstallSummary::Conflict {
                target: PathBuf::from("/usr/local/bin/githunk"),
                existing: PathBuf::from("/opt/bin/githunk"),
            },
            CliInstallSummary::Conflict { .. }
        ));
        assert!(matches!(
            host.reveal_in_file_manager(Path::new("/repo")),
            Err(PlatformError::Unsupported(_))
        ));
        assert!(matches!(
            host.open_in_external_app(Some("vscode"), Path::new("/repo")),
            Err(PlatformError::Unsupported(_))
        ));
        assert_eq!(
            host.normalize_path(Path::new("/a/./b/../c")),
            PathBuf::from("/a/c")
        );
        assert_eq!(
            normalize_lexical_path(Path::new("/../../x/y")),
            PathBuf::from("/x/y")
        );
        assert!(HostCapabilities::desktop().can_connect_ssh);
        assert!(!HostCapabilities::web().can_connect_ssh);
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn local_file_stores_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "githunk-platform-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let settings = LocalFileSettingsStore::new(dir.join("settings.json"));
        assert_eq!(settings.load_raw().unwrap(), None);
        settings.save_raw(br#"{"ok":true}"#).unwrap();
        assert_eq!(
            settings.load_raw().unwrap().as_deref(),
            Some(br#"{"ok":true}"#.as_slice())
        );

        let workspaces = LocalFileWorkspaceStore::new(dir.join("workspaces.json"));
        workspaces.save_raw(br#"{"tabs":[]}"#).unwrap();
        assert_eq!(
            workspaces.load_raw().unwrap().as_deref(),
            Some(br#"{"tabs":[]}"#.as_slice())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
