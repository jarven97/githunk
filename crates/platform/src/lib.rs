use std::path::{Path, PathBuf};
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

    fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| PlatformError::Io(format!("{}: {err}", parent.display())))?;
        }
        let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
        fs::write(&tmp, bytes)
            .map_err(|err| PlatformError::Io(format!("{}: {err}", tmp.display())))?;
        if let Err(err) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(PlatformError::Io(format!("{}: {err}", path.display())));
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
