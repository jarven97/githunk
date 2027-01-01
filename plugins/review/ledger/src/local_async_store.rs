use std::path::PathBuf;
use std::sync::Arc;

use githunk_executor::{AsyncDeliveryRunner, BoxFuture, GithunkExecutor, GithunkExecutorPool};

use crate::async_store::{AsyncReviewStore, AsyncReviewStoreError, map_review_ledger_error};
use crate::local_store::LocalReviewStore;
use crate::{
    BranchReviewBookmark, ReviewQuery, ReviewRecord, ReviewRecordSource, ReviewStoreStats,
    ReviewTarget,
};

fn spawn_io<T: Send + 'static>(
    runner: Option<&AsyncDeliveryRunner>,
    task: impl FnOnce() -> Result<T, AsyncReviewStoreError> + Send + 'static,
) -> BoxFuture<'static, Result<T, AsyncReviewStoreError>> {
    let inner_rx =
        GithunkExecutor::global().spawn_oneshot(GithunkExecutorPool::DiffAndMetadata, task);
    if let Some(deliver) = runner {
        let (tx, rx) = futures::channel::oneshot::channel();
        deliver(Box::new(move || {
            let result = futures::executor::block_on(inner_rx)
                .map_err(|_| {
                    AsyncReviewStoreError::Transport("background storage task dropped".to_owned())
                })
                .and_then(|res| res);
            let _ = tx.send(result);
        }));
        Box::pin(async move {
            rx.await.map_err(|_| {
                AsyncReviewStoreError::Transport("background storage task dropped".to_owned())
            })?
        })
    } else {
        Box::pin(async move {
            inner_rx.await.map_err(|_| {
                AsyncReviewStoreError::Transport("background storage task dropped".to_owned())
            })?
        })
    }
}

/// Asynchronous wrapper around [`LocalReviewStore`] dispatching file I/O onto
/// [`GithunkExecutorPool::DiffAndMetadata`].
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
    ) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store.query_records(&query).map_err(map_review_ledger_error)
        })
    }

    fn save_record(
        &self,
        record: ReviewRecord,
    ) -> BoxFuture<'_, Result<(), AsyncReviewStoreError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store.save_record(&record).map_err(map_review_ledger_error)
        })
    }

    fn delete_record(
        &self,
        id: String,
        created_at: i64,
    ) -> BoxFuture<'_, Result<bool, AsyncReviewStoreError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store
                .delete_record(&id, created_at)
                .map_err(map_review_ledger_error)
        })
    }

    fn load_all_records(&self) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>> {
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
    ) -> BoxFuture<'_, Result<Option<ReviewRecord>, AsyncReviewStoreError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store
                .find_latest_record_for_target(&repo_id, submodule_path.as_deref(), &target)
                .map_err(map_review_ledger_error)
        })
    }

    fn load_bookmarks(
        &self,
    ) -> BoxFuture<'_, Result<Vec<BranchReviewBookmark>, AsyncReviewStoreError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store.load_bookmarks().map_err(map_review_ledger_error)
        })
    }

    fn bookmark_for(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<Option<BranchReviewBookmark>, AsyncReviewStoreError>> {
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
    ) -> BoxFuture<'_, Result<(), AsyncReviewStoreError>> {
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
    ) -> BoxFuture<'_, Result<bool, AsyncReviewStoreError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || {
            store
                .remove_bookmark(&common_dir, &branch_ref)
                .map_err(map_review_ledger_error)
        })
    }

    fn stats(&self) -> BoxFuture<'_, Result<ReviewStoreStats, AsyncReviewStoreError>> {
        let store = Arc::clone(&self.store);
        spawn_io(self.runner.as_ref(), move || Ok(store.stats()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReviewAuthorRef, ReviewSource, ReviewVerdict};

    #[test]
    fn local_async_review_store_saves_queries_and_deletes_records() {
        let dir = std::env::temp_dir().join(format!(
            "githunk-review-async-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = LocalAsyncReviewStore::new(LocalReviewStore::new(dir.clone()));
        let record = ReviewRecord {
            id: "rec-1".to_owned(),
            source: ReviewSource::Local,
            repo_id: "repo-1".to_owned(),
            submodule_path: None,
            target: ReviewTarget::Commit {
                oid: "a".repeat(40),
            },
            reviewer: ReviewAuthorRef {
                name: "Tester".to_owned(),
                email: "tester@example.com".to_owned(),
            },
            reviewees: Vec::new(),
            verdict: ReviewVerdict::Approved,
            summary: "LGTM".to_owned(),
            comments: Vec::new(),
            total_files: 1,
            covered_commits: 1,
            covered_insertions: 10,
            covered_deletions: 2,
            created_at: 1_700_000_000,
            updated_at: 1_700_000_000,
        };
        futures::executor::block_on(store.save_record(record.clone())).unwrap();
        let all = futures::executor::block_on(store.load_all_records()).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, "rec-1");
        let stats = futures::executor::block_on(store.stats()).unwrap();
        assert_eq!(stats.total_records, 1);
        assert!(
            futures::executor::block_on(store.delete_record("rec-1".into(), 1_700_000_000))
                .unwrap()
        );
        let after = futures::executor::block_on(store.load_all_records()).unwrap();
        assert!(after.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
