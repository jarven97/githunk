use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use githunk_executor::BoxFuture;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    BranchReviewBookmark, ReviewLedgerError, ReviewQuery, ReviewRecord, ReviewStoreStats,
    ReviewTarget,
};

#[derive(Debug, Clone, Error, Serialize, Deserialize)]
pub enum AsyncReviewStoreError {
    #[error("I/O error: {0}")]
    Io(String),
    #[error("operation not supported: {0}")]
    Unsupported(String),
    #[error("remote transport error: {0}")]
    Transport(String),
}

impl From<ReviewLedgerError> for AsyncReviewStoreError {
    fn from(err: ReviewLedgerError) -> Self {
        map_review_ledger_error(err)
    }
}

/// Asynchronous persistence contract for review ledger records and branch bookmarks.
pub trait AsyncReviewStore {
    fn query_records(
        &self,
        query: ReviewQuery,
    ) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>>;

    fn save_record(&self, record: ReviewRecord)
    -> BoxFuture<'_, Result<(), AsyncReviewStoreError>>;

    fn delete_record(
        &self,
        id: String,
        created_at: i64,
    ) -> BoxFuture<'_, Result<bool, AsyncReviewStoreError>>;

    fn load_all_records(&self) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>>;

    fn find_latest_record_for_target(
        &self,
        repo_id: String,
        submodule_path: Option<String>,
        target: ReviewTarget,
    ) -> BoxFuture<'_, Result<Option<ReviewRecord>, AsyncReviewStoreError>>;

    fn load_bookmarks(
        &self,
    ) -> BoxFuture<'_, Result<Vec<BranchReviewBookmark>, AsyncReviewStoreError>>;

    fn bookmark_for(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<Option<BranchReviewBookmark>, AsyncReviewStoreError>>;

    fn upsert_bookmark(
        &self,
        bookmark: BranchReviewBookmark,
    ) -> BoxFuture<'_, Result<(), AsyncReviewStoreError>>;

    fn remove_bookmark(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<bool, AsyncReviewStoreError>>;

    fn stats(&self) -> BoxFuture<'_, Result<ReviewStoreStats, AsyncReviewStoreError>>;
}

pub fn map_review_ledger_error(err: ReviewLedgerError) -> AsyncReviewStoreError {
    match err {
        ReviewLedgerError::Io(io_err) => AsyncReviewStoreError::Io(io_err.to_string()),
        ReviewLedgerError::Json(json_err) => AsyncReviewStoreError::Io(json_err.to_string()),
    }
}

/// In-memory [`AsyncReviewStore`] used for Demo mode, Web startup before RPC
/// handshake, and unit tests.
#[derive(Clone, Default)]
pub struct MemoryAsyncReviewStore {
    inner: Arc<Mutex<MemoryReviewInner>>,
}

#[derive(Default)]
struct MemoryReviewInner {
    records: Vec<ReviewRecord>,
    bookmarks: Vec<BranchReviewBookmark>,
}

impl AsyncReviewStore for MemoryAsyncReviewStore {
    fn query_records(
        &self,
        query: ReviewQuery,
    ) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let guard = inner.lock().map_err(|e| {
                AsyncReviewStoreError::Io(format!("memory review store poisoned: {e}"))
            })?;
            let mut out: Vec<ReviewRecord> = guard
                .records
                .iter()
                .filter(|rec| {
                    if let Some(since) = query.since_ts
                        && rec.created_at < since
                    {
                        return false;
                    }
                    if let Some(until) = query.until_ts
                        && rec.created_at > until
                    {
                        return false;
                    }
                    if let Some(ref ids) = query.repo_ids
                        && !ids.contains(&rec.repo_id)
                    {
                        return false;
                    }
                    true
                })
                .cloned()
                .collect();
            out.sort_by_key(|r| std::cmp::Reverse(r.created_at));
            Ok(out)
        })
    }

    fn save_record(
        &self,
        record: ReviewRecord,
    ) -> BoxFuture<'_, Result<(), AsyncReviewStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut guard = inner.lock().map_err(|e| {
                AsyncReviewStoreError::Io(format!("memory review store poisoned: {e}"))
            })?;
            if let Some(slot) = guard.records.iter_mut().find(|r| r.id == record.id) {
                *slot = record;
            } else {
                guard.records.push(record);
            }
            Ok(())
        })
    }

    fn delete_record(
        &self,
        id: String,
        _created_at: i64,
    ) -> BoxFuture<'_, Result<bool, AsyncReviewStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut guard = inner.lock().map_err(|e| {
                AsyncReviewStoreError::Io(format!("memory review store poisoned: {e}"))
            })?;
            let before = guard.records.len();
            guard.records.retain(|r| r.id != id);
            Ok(guard.records.len() != before)
        })
    }

    fn load_all_records(&self) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>> {
        self.query_records(ReviewQuery::default())
    }

    fn find_latest_record_for_target(
        &self,
        repo_id: String,
        submodule_path: Option<String>,
        target: ReviewTarget,
    ) -> BoxFuture<'_, Result<Option<ReviewRecord>, AsyncReviewStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let guard = inner.lock().map_err(|e| {
                AsyncReviewStoreError::Io(format!("memory review store poisoned: {e}"))
            })?;
            let found = guard
                .records
                .iter()
                .filter(|rec| {
                    rec.repo_id == repo_id
                        && rec.submodule_path == submodule_path
                        && rec.target == target
                })
                .max_by_key(|rec| rec.updated_at)
                .cloned();
            Ok(found)
        })
    }

    fn load_bookmarks(
        &self,
    ) -> BoxFuture<'_, Result<Vec<BranchReviewBookmark>, AsyncReviewStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let guard = inner.lock().map_err(|e| {
                AsyncReviewStoreError::Io(format!("memory review store poisoned: {e}"))
            })?;
            Ok(guard.bookmarks.clone())
        })
    }

    fn bookmark_for(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<Option<BranchReviewBookmark>, AsyncReviewStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let guard = inner.lock().map_err(|e| {
                AsyncReviewStoreError::Io(format!("memory review store poisoned: {e}"))
            })?;
            Ok(guard
                .bookmarks
                .iter()
                .find(|bm| bm.repo_common_dir == common_dir && bm.branch_ref == branch_ref)
                .cloned())
        })
    }

    fn upsert_bookmark(
        &self,
        bookmark: BranchReviewBookmark,
    ) -> BoxFuture<'_, Result<(), AsyncReviewStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut guard = inner.lock().map_err(|e| {
                AsyncReviewStoreError::Io(format!("memory review store poisoned: {e}"))
            })?;
            if let Some(slot) = guard.bookmarks.iter_mut().find(|bm| {
                bm.repo_common_dir == bookmark.repo_common_dir
                    && bm.branch_ref == bookmark.branch_ref
            }) {
                *slot = bookmark;
            } else {
                guard.bookmarks.push(bookmark);
            }
            Ok(())
        })
    }

    fn remove_bookmark(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<bool, AsyncReviewStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut guard = inner.lock().map_err(|e| {
                AsyncReviewStoreError::Io(format!("memory review store poisoned: {e}"))
            })?;
            let before = guard.bookmarks.len();
            guard
                .bookmarks
                .retain(|bm| !(bm.repo_common_dir == common_dir && bm.branch_ref == branch_ref));
            Ok(guard.bookmarks.len() != before)
        })
    }

    fn stats(&self) -> BoxFuture<'_, Result<ReviewStoreStats, AsyncReviewStoreError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let guard = inner.lock().map_err(|e| {
                AsyncReviewStoreError::Io(format!("memory review store poisoned: {e}"))
            })?;
            Ok(ReviewStoreStats {
                total_records: guard.records.len(),
                total_bookmarks: guard.bookmarks.len(),
            })
        })
    }
}

/// Interior-mutable handle delegating [`AsyncReviewStore`] calls to a swappable
/// backing store. Used by hosts like `apps/web` that boot with an in-memory
/// store and swap in a live RPC store once the WebSocket handshake completes.
#[derive(Clone)]
pub struct SwappableAsyncReviewStore {
    inner: Rc<RefCell<Rc<dyn AsyncReviewStore>>>,
}

impl SwappableAsyncReviewStore {
    pub fn new(initial: Rc<dyn AsyncReviewStore>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(initial)),
        }
    }

    pub fn replace(&self, next: Rc<dyn AsyncReviewStore>) {
        *self.inner.borrow_mut() = next;
    }

    pub fn current(&self) -> Rc<dyn AsyncReviewStore> {
        Rc::clone(&self.inner.borrow())
    }
}

impl AsyncReviewStore for SwappableAsyncReviewStore {
    fn query_records(
        &self,
        query: ReviewQuery,
    ) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>> {
        let store = self.current();
        Box::pin(async move { store.query_records(query).await })
    }

    fn save_record(
        &self,
        record: ReviewRecord,
    ) -> BoxFuture<'_, Result<(), AsyncReviewStoreError>> {
        let store = self.current();
        Box::pin(async move { store.save_record(record).await })
    }

    fn delete_record(
        &self,
        id: String,
        created_at: i64,
    ) -> BoxFuture<'_, Result<bool, AsyncReviewStoreError>> {
        let store = self.current();
        Box::pin(async move { store.delete_record(id, created_at).await })
    }

    fn load_all_records(&self) -> BoxFuture<'_, Result<Vec<ReviewRecord>, AsyncReviewStoreError>> {
        let store = self.current();
        Box::pin(async move { store.load_all_records().await })
    }

    fn find_latest_record_for_target(
        &self,
        repo_id: String,
        submodule_path: Option<String>,
        target: ReviewTarget,
    ) -> BoxFuture<'_, Result<Option<ReviewRecord>, AsyncReviewStoreError>> {
        let store = self.current();
        Box::pin(async move {
            store
                .find_latest_record_for_target(repo_id, submodule_path, target)
                .await
        })
    }

    fn load_bookmarks(
        &self,
    ) -> BoxFuture<'_, Result<Vec<BranchReviewBookmark>, AsyncReviewStoreError>> {
        let store = self.current();
        Box::pin(async move { store.load_bookmarks().await })
    }

    fn bookmark_for(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<Option<BranchReviewBookmark>, AsyncReviewStoreError>> {
        let store = self.current();
        Box::pin(async move { store.bookmark_for(common_dir, branch_ref).await })
    }

    fn upsert_bookmark(
        &self,
        bookmark: BranchReviewBookmark,
    ) -> BoxFuture<'_, Result<(), AsyncReviewStoreError>> {
        let store = self.current();
        Box::pin(async move { store.upsert_bookmark(bookmark).await })
    }

    fn remove_bookmark(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<bool, AsyncReviewStoreError>> {
        let store = self.current();
        Box::pin(async move { store.remove_bookmark(common_dir, branch_ref).await })
    }

    fn stats(&self) -> BoxFuture<'_, Result<ReviewStoreStats, AsyncReviewStoreError>> {
        let store = self.current();
        Box::pin(async move { store.stats().await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReviewAuthorRef, ReviewComment, ReviewSource, ReviewVerdict};

    fn sample_record(id: &str) -> ReviewRecord {
        ReviewRecord {
            id: id.to_owned(),
            source: ReviewSource::Local,
            repo_id: "r_1".to_owned(),
            submodule_path: None,
            target: ReviewTarget::Commit {
                oid: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            },
            reviewer: ReviewAuthorRef {
                name: "Alice".to_owned(),
                email: "alice@example.com".to_owned(),
            },
            reviewees: Vec::new(),
            verdict: ReviewVerdict::Approved,
            summary: "LGTM".to_owned(),
            comments: vec![ReviewComment {
                id: "c1".to_owned(),
                path: "src/lib.rs".to_owned(),
                side: Some("modified".to_owned()),
                start_line: Some(1),
                end_line: Some(1),
                code_excerpt: None,
                body: "Nice".to_owned(),
                target_author: None,
                resolved: false,
                created_at: 100,
            }],
            total_files: 1,
            covered_commits: 1,
            covered_insertions: 1,
            covered_deletions: 0,
            created_at: 100,
            updated_at: 100,
        }
    }

    #[test]
    fn memory_async_review_store_round_trips() {
        futures::executor::block_on(async {
            let reviews = MemoryAsyncReviewStore::default();
            let rec = sample_record("rev-1");
            reviews.save_record(rec.clone()).await.unwrap();
            assert_eq!(reviews.load_all_records().await.unwrap().len(), 1);
            assert!(
                reviews
                    .find_latest_record_for_target("r_1".to_owned(), None, rec.target.clone())
                    .await
                    .unwrap()
                    .is_some()
            );
            let bm = BranchReviewBookmark {
                repo_common_dir: PathBuf::from("/repo/.git"),
                branch_ref: "refs/heads/feat".to_owned(),
                last_reviewed_oid: "abc".to_owned(),
                base_branch: Some("main".to_owned()),
                last_review_id: "rev-1".to_owned(),
                updated_at: 101,
            };
            reviews.upsert_bookmark(bm).await.unwrap();
            assert_eq!(reviews.stats().await.unwrap().total_bookmarks, 1);
            assert!(
                reviews
                    .remove_bookmark(PathBuf::from("/repo/.git"), "refs/heads/feat".to_owned())
                    .await
                    .unwrap()
            );
            assert!(
                reviews
                    .delete_record("rev-1".to_owned(), 100)
                    .await
                    .unwrap()
            );
            assert_eq!(reviews.stats().await.unwrap().total_records, 0);
        });
    }

    #[test]
    fn swappable_async_review_store_delegates_after_replace() {
        futures::executor::block_on(async {
            let first = Rc::new(MemoryAsyncReviewStore::default());
            first.save_record(sample_record("rev-first")).await.unwrap();

            let swappable = SwappableAsyncReviewStore::new(first);
            assert_eq!(swappable.stats().await.unwrap().total_records, 1);

            let second = Rc::new(MemoryAsyncReviewStore::default());
            second.save_record(sample_record("rev-a")).await.unwrap();
            second.save_record(sample_record("rev-b")).await.unwrap();
            swappable.replace(second);

            assert_eq!(swappable.stats().await.unwrap().total_records, 2);
        });
    }
}
