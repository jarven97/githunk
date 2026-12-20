use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use githunk_executor::{GitExecutor, GitExecutorPool};

use crate::BackendError;
use crate::async_api::{AsyncDeliveryRunner, AsyncPersistenceStore, BoxFuture};

fn spawn_io<T: Send + 'static>(
    runner: Option<&AsyncDeliveryRunner>,
    task: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
) -> BoxFuture<'static, Result<T, BackendError>> {
    let inner_rx = GitExecutor::global().spawn_oneshot(GitExecutorPool::DiffAndMetadata, task);
    if let Some(deliver) = runner {
        let (tx, rx) = futures::channel::oneshot::channel();
        deliver(Box::new(move || {
            let result = futures::executor::block_on(inner_rx)
                .map_err(|_| BackendError::Transport("background storage task dropped".to_owned()))
                .and_then(|res| res);
            let _ = tx.send(result);
        }));
        Box::pin(async move {
            rx.await.map_err(|_| {
                BackendError::Transport("background storage task dropped".to_owned())
            })?
        })
    } else {
        Box::pin(async move {
            inner_rx.await.map_err(|_| {
                BackendError::Transport("background storage task dropped".to_owned())
            })?
        })
    }
}

fn read_optional_utf8(path: &Path) -> Result<Option<String>, BackendError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(BackendError::Io(format!("{}: {err}", path.display()))),
    }
}

fn write_atomic_utf8(path: &Path, json: &str) -> Result<(), BackendError> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|err| BackendError::Io(format!("{}: {err}", parent.display())))?;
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
            .map_err(|err| BackendError::Io(format!("{}: {err}", tmp.display())))?;
        file.write_all(json.as_bytes())
            .map_err(|err| BackendError::Io(format!("{}: {err}", tmp.display())))?;
        file.sync_all()
            .map_err(|err| BackendError::Io(format!("{}: {err}", tmp.display())))?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Err(err) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(BackendError::Io(format!("{}: {err}", path.display())));
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Err(err) = fs::rename(&tmp, path) {
            if !path.exists() {
                let _ = fs::remove_file(&tmp);
                return Err(BackendError::Io(format!("{}: {err}", path.display())));
            }
            let backup =
                path.with_file_name(format!(".{file_name}.{}.{seq}.bak", std::process::id()));
            let _ = fs::remove_file(&backup);
            fs::rename(path, &backup)
                .map_err(|e| BackendError::Io(format!("{}: {e}", path.display())))?;
            match fs::rename(&tmp, path) {
                Ok(()) => {
                    let _ = fs::remove_file(&backup);
                }
                Err(replace_err) => {
                    let _ = fs::rename(&backup, path);
                    let _ = fs::remove_file(&tmp);
                    return Err(BackendError::Io(format!(
                        "{}: {replace_err}",
                        path.display()
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Asynchronous local JSON file store for settings, keymap, and workspaces.
#[derive(Clone)]
pub struct LocalFileAsyncPersistenceStore {
    settings_path: PathBuf,
    keymap_path: PathBuf,
    workspaces_path: PathBuf,
    runner: Option<AsyncDeliveryRunner>,
}

impl std::fmt::Debug for LocalFileAsyncPersistenceStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalFileAsyncPersistenceStore")
            .field("settings_path", &self.settings_path)
            .field("keymap_path", &self.keymap_path)
            .field("workspaces_path", &self.workspaces_path)
            .finish()
    }
}

impl LocalFileAsyncPersistenceStore {
    pub fn new(settings_path: PathBuf, keymap_path: PathBuf, workspaces_path: PathBuf) -> Self {
        Self {
            settings_path,
            keymap_path,
            workspaces_path,
            runner: None,
        }
    }

    pub fn with_runner(
        settings_path: PathBuf,
        keymap_path: PathBuf,
        workspaces_path: PathBuf,
        runner: AsyncDeliveryRunner,
    ) -> Self {
        Self {
            settings_path,
            keymap_path,
            workspaces_path,
            runner: Some(runner),
        }
    }
}

impl AsyncPersistenceStore for LocalFileAsyncPersistenceStore {
    fn load_settings_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let path = self.settings_path.clone();
        spawn_io(self.runner.as_ref(), move || read_optional_utf8(&path))
    }

    fn save_settings_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
        let path = self.settings_path.clone();
        spawn_io(self.runner.as_ref(), move || {
            write_atomic_utf8(&path, &json)
        })
    }

    fn load_keymap_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let path = self.keymap_path.clone();
        spawn_io(self.runner.as_ref(), move || read_optional_utf8(&path))
    }

    fn save_keymap_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
        let path = self.keymap_path.clone();
        spawn_io(self.runner.as_ref(), move || {
            write_atomic_utf8(&path, &json)
        })
    }

    fn load_workspaces_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let path = self.workspaces_path.clone();
        spawn_io(self.runner.as_ref(), move || read_optional_utf8(&path))
    }

    fn save_workspaces_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
        let path = self.workspaces_path.clone();
        spawn_io(self.runner.as_ref(), move || {
            write_atomic_utf8(&path, &json)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn local_file_async_persistence_round_trips() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "githunk-local-persist-{}-{nonce}",
            std::process::id()
        ));
        let store = LocalFileAsyncPersistenceStore::new(
            dir.join("settings.json"),
            dir.join("keymap.json"),
            dir.join("workspaces.json"),
        );

        futures::executor::block_on(async {
            assert_eq!(store.load_settings_json().await.unwrap(), None);
            store
                .save_settings_json("{\"font_size\":14}".to_owned())
                .await
                .unwrap();
            assert_eq!(
                store.load_settings_json().await.unwrap().as_deref(),
                Some("{\"font_size\":14}")
            );
            store
                .save_workspaces_json("{\"version\":1}".to_owned())
                .await
                .unwrap();
            assert_eq!(
                store.load_workspaces_json().await.unwrap().as_deref(),
                Some("{\"version\":1}")
            );
        });

        let _ = fs::remove_dir_all(&dir);
    }
}
