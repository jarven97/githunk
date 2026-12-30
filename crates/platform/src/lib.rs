use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[cfg(not(target_family = "wasm"))]
pub use githunk_util::path::canonicalize_path;
pub use githunk_util::path::{
    format_windows_shell_path_str, normalize_lexical_path, normalize_path_key,
    normalize_path_key_lexical, normalize_posix_path, path_starts_with, path_starts_with_lexical,
    paths_equivalent, paths_equivalent_lexical, strip_path_prefix_posix,
    strip_path_prefix_posix_lexical, strip_windows_verbatim_prefix, to_posix_path_string,
    windows_shell_path,
};
pub use githunk_util::text::{TextLineReplaceError, replace_lines_in_text};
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

/// Returns the shared GitHunk application data directory for the current platform:
/// - macOS: `~/Library/Application Support/dev.GitHunk.GitHunk`
/// - Windows: `%APPDATA%/GitHunk`
/// - Linux / other Unix: `~/.githunk`
/// - wasm32: `.`
pub fn default_app_data_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(|home| {
                PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("dev.GitHunk.GitHunk")
            })
            .unwrap_or_else(std::env::temp_dir)
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("GitHunk")
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(".githunk"))
            .unwrap_or_else(std::env::temp_dir)
    }
    #[cfg(target_family = "wasm")]
    {
        PathBuf::from(".")
    }
}

#[cfg(not(target_family = "wasm"))]
mod local_fs {
    use std::fs;
    use std::path::Path;

    use super::PlatformError;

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
}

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

    /// Reads a workspace file strictly contained within `root`.
    fn read_workspace_file(&self, root: &Path, rel_path: &Path) -> Result<Vec<u8>, PlatformError> {
        let _ = (root, rel_path);
        Err(PlatformError::Unsupported("read_workspace_file".to_owned()))
    }

    /// Atomically writes a workspace file strictly contained within `root`.
    fn write_workspace_file(
        &self,
        root: &Path,
        rel_path: &Path,
        contents: &[u8],
    ) -> Result<(), PlatformError> {
        let _ = (root, rel_path, contents);
        Err(PlatformError::Unsupported(
            "write_workspace_file".to_owned(),
        ))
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

/// Validates that `rel_path` is a non-empty relative path whose canonicalized
/// location is an existing regular file strictly inside canonicalized `root`.
#[cfg(not(target_family = "wasm"))]
pub fn resolve_workspace_file_within_root(
    root: &Path,
    rel_path: &Path,
) -> Result<PathBuf, PlatformError> {
    use std::path::Component;

    if rel_path.as_os_str().is_empty() {
        return Err(PlatformError::Failed("empty relative path".to_owned()));
    }
    if rel_path.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(PlatformError::Failed(format!(
            "path escapes workspace root: {}",
            rel_path.display()
        )));
    }
    let canon_root = githunk_util::path::canonicalize_path(root)
        .map_err(|err| PlatformError::Failed(format!("canonicalize root failed: {err}")))?;
    let canon_target = githunk_util::path::canonicalize_path(&root.join(rel_path))
        .map_err(|err| PlatformError::Failed(format!("canonicalize target failed: {err}")))?;
    if !path_starts_with_lexical(&canon_target, &canon_root)
        || paths_equivalent_lexical(&canon_target, &canon_root)
    {
        return Err(PlatformError::Failed(format!(
            "path escapes workspace root: {}",
            rel_path.display()
        )));
    }
    if !canon_target.is_file() {
        return Err(PlatformError::Failed(format!(
            "target is not a regular file: {}",
            rel_path.display()
        )));
    }
    Ok(canon_target)
}

#[cfg(not(target_family = "wasm"))]
pub fn read_workspace_file_native(root: &Path, rel_path: &Path) -> Result<Vec<u8>, PlatformError> {
    let target = resolve_workspace_file_within_root(root, rel_path)?;
    std::fs::read(&target).map_err(|err| PlatformError::Failed(err.to_string()))
}

#[cfg(not(target_family = "wasm"))]
pub fn write_workspace_file_native(
    root: &Path,
    rel_path: &Path,
    contents: &[u8],
) -> Result<(), PlatformError> {
    let target = resolve_workspace_file_within_root(root, rel_path)?;
    write_atomic_bytes(&target, contents).map_err(|err| PlatformError::Failed(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_app_data_dir_is_non_empty() {
        let dir = default_app_data_dir();
        assert!(!dir.as_os_str().is_empty());
    }

    #[test]
    fn noop_app_host_and_lexical_normalization_behave_predictably() {
        let host = NoopAppHost;
        let caps = host.capabilities();
        assert!(!caps.is_desktop);
        assert!(!caps.can_use_terminal);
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
        assert!(HostCapabilities::desktop().is_desktop);
        assert!(!HostCapabilities::web().is_desktop);
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn write_atomic_bytes_round_trips() {
        let dir = std::env::temp_dir().join(format!(
            "githunk-platform-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let target = dir.join("nested").join("settings.json");
        write_atomic_bytes(&target, br#"{"ok":true}"#).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), br#"{"ok":true}"#);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn workspace_file_io_validates_containment_and_round_trips() {
        let base = std::env::temp_dir().join(format!(
            "githunk-ws-file-io-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let root = base.join("repo");
        let outside = base.join("outside.txt");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), b"fn a() {}\n").unwrap();
        std::fs::write(&outside, b"secret").unwrap();

        assert_eq!(
            read_workspace_file_native(&root, Path::new("src/lib.rs")).unwrap(),
            b"fn a() {}\n"
        );
        write_workspace_file_native(&root, Path::new("src/lib.rs"), b"fn b() {}\n").unwrap();
        assert_eq!(
            read_workspace_file_native(&root, Path::new("src/lib.rs")).unwrap(),
            b"fn b() {}\n"
        );

        assert!(resolve_workspace_file_within_root(&root, Path::new("")).is_err());
        assert!(resolve_workspace_file_within_root(&root, Path::new("../outside.txt")).is_err());
        assert!(resolve_workspace_file_within_root(&root, &outside).is_err());

        #[cfg(unix)]
        {
            let link = root.join("src/escape.txt");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(
                resolve_workspace_file_within_root(&root, Path::new("src/escape.txt")).is_err()
            );
        }

        let _ = std::fs::remove_dir_all(&base);
    }
}
