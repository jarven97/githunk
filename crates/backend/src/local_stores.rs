use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_executor::{GitExecutor, GitExecutorPool};
use githunk_review_ledger::{
    BranchReviewBookmark, LocalReviewStore, ReviewQuery, ReviewRecord, ReviewRecordSource,
    ReviewStoreStats, ReviewTarget,
};

use crate::BackendError;
use crate::async_api::{
    AsyncDeliveryRunner, AsyncPersistenceStore, AsyncReviewStore, BoxFuture,
    map_review_ledger_error,
};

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

/// Asynchronous wrapper around [`LocalReviewStore`] dispatching file I/O onto
/// [`GitExecutorPool::DiffAndMetadata`].
#[derive(Clone)]
pub struct LocalAsyncReviewStore {
    store: Arc<LocalReviewStore>,
    runner: Option<AsyncDeliveryRunner>,
}

impl LocalAsyncReviewStore {
    pub fn new(store: LocalReviewStore) -> Self {
        Self {
            store: Arc::new(store),
            runner: None,
        }
    }

    pub fn with_runner(store: LocalReviewStore, runner: AsyncDeliveryRunner) -> Self {
        Self {
            store: Arc::new(store),
            runner: Some(runner),
        }
    }

    pub fn from_arc(store: Arc<LocalReviewStore>) -> Self {
        Self {
            store,
            runner: None,
        }
    }
}

impl AsyncReviewStore for LocalAsyncReviewStore {
    fn query_records(
        &self,
        query: ReviewQuery,
    ) -> BoxFuture<'_, Result<Vec<ReviewRecord>, BackendError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store.query_records(&query).map_err(map_review_ledger_error)
        })
    }

    fn save_record(&self, record: ReviewRecord) -> BoxFuture<'_, Result<(), BackendError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store.save_record(&record).map_err(map_review_ledger_error)
        })
    }

    fn delete_record(
        &self,
        id: String,
        created_at: i64,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store
                .delete_record(&id, created_at)
                .map_err(map_review_ledger_error)
        })
    }

    fn load_all_records(&self) -> BoxFuture<'_, Result<Vec<ReviewRecord>, BackendError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store.load_all_records().map_err(map_review_ledger_error)
        })
    }

    fn find_latest_record_for_target(
        &self,
        repo_id: String,
        submodule_path: Option<String>,
        target: ReviewTarget,
    ) -> BoxFuture<'_, Result<Option<ReviewRecord>, BackendError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store
                .find_latest_record_for_target(&repo_id, submodule_path.as_deref(), &target)
                .map_err(map_review_ledger_error)
        })
    }

    fn load_bookmarks(&self) -> BoxFuture<'_, Result<Vec<BranchReviewBookmark>, BackendError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store.load_bookmarks().map_err(map_review_ledger_error)
        })
    }

    fn bookmark_for(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<Option<BranchReviewBookmark>, BackendError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store
                .bookmark_for(&common_dir, &branch_ref)
                .map_err(map_review_ledger_error)
        })
    }

    fn upsert_bookmark(
        &self,
        bookmark: BranchReviewBookmark,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store
                .upsert_bookmark(bookmark)
                .map_err(map_review_ledger_error)
        })
    }

    fn remove_bookmark(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store
                .remove_bookmark(&common_dir, &branch_ref)
                .map_err(map_review_ledger_error)
        })
    }

    fn stats(&self) -> BoxFuture<'_, Result<ReviewStoreStats, BackendError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || Ok(store.stats()))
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
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| BackendError::Io(format!("{}: {err}", parent.display())))?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, json.as_bytes())
        .map_err(|err| BackendError::Io(format!("{}: {err}", tmp.display())))?;
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(BackendError::Io(format!("{}: {err}", path.display())));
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
