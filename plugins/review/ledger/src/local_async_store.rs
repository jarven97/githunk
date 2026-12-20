use std::path::PathBuf;
use std::sync::Arc;

use githunk_backend::{AsyncDeliveryRunner, BackendError, BoxFuture};
use githunk_executor::{GitExecutor, GitExecutorPool};

use crate::async_store::{AsyncReviewStore, map_review_ledger_error};
use crate::local_store::LocalReviewStore;
use crate::{
    BranchReviewBookmark, ReviewQuery, ReviewRecord, ReviewRecordSource, ReviewStoreStats,
    ReviewTarget,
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
