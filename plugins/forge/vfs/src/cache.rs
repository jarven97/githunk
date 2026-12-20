use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_git_types::FileDiff;
use githunk_plugin_forge_api::{ForgeCompareFile, ForgeTreeEntry};
use lru::LruCache;
use parking_lot::Mutex;

/// Snapshot of cache hit/miss counters for telemetry and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
}

/// Bounded in-memory LRU cache for immutable Git objects fetched from a Forge
/// API (trees keyed by commit/tree SHA, blobs keyed by `(sha, path)`, compare
/// file lists keyed by `(base_sha, head_sha)`, and computed full [`FileDiff`]s
/// keyed by `(base_sha, head_sha, path)`).
pub struct ImmutableShaCache {
    trees: Mutex<LruCache<String, Vec<ForgeTreeEntry>>>,
    blobs: Mutex<LruCache<(String, String), String>>,
    compares: Mutex<LruCache<(String, String), Vec<ForgeCompareFile>>>,
    file_diffs: Mutex<LruCache<(String, String, String), FileDiff>>,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl Default for ImmutableShaCache {
    fn default() -> Self {
        Self::new(64, 512, 64)
    }
}

impl ImmutableShaCache {
    pub fn new(tree_cap: usize, blob_cap: usize, compare_cap: usize) -> Self {
        let diff_cap = blob_cap.clamp(32, 256);
        Self {
            trees: Mutex::new(LruCache::new(
                NonZeroUsize::new(tree_cap.max(1)).expect("non-zero tree cap"),
            )),
            blobs: Mutex::new(LruCache::new(
                NonZeroUsize::new(blob_cap.max(1)).expect("non-zero blob cap"),
            )),
            compares: Mutex::new(LruCache::new(
                NonZeroUsize::new(compare_cap.max(1)).expect("non-zero compare cap"),
            )),
            file_diffs: Mutex::new(LruCache::new(
                NonZeroUsize::new(diff_cap).expect("non-zero diff cap"),
            )),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        }
    }

    pub fn stats(&self) -> CacheStats {
        CacheStats {
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
        }
    }

    pub fn get_tree(&self, sha: &str) -> Option<Vec<ForgeTreeEntry>> {
        let mut cache = self.trees.lock();
        if let Some(entries) = cache.get(sha) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some(entries.clone())
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    pub fn put_tree(&self, sha: String, entries: Vec<ForgeTreeEntry>) {
        self.trees.lock().put(sha, entries);
    }

    pub fn get_blob(&self, sha: &str, path: &str) -> Option<String> {
        let mut cache = self.blobs.lock();
        let key = (sha.to_owned(), path.to_owned());
        if let Some(content) = cache.get(&key) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some(content.clone())
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    pub fn put_blob(&self, sha: String, path: String, content: String) {
        self.blobs.lock().put((sha, path), content);
    }

    pub fn get_compare(&self, base_sha: &str, head_sha: &str) -> Option<Vec<ForgeCompareFile>> {
        let mut cache = self.compares.lock();
        let key = (base_sha.to_owned(), head_sha.to_owned());
        if let Some(files) = cache.get(&key) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some(files.clone())
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    pub fn put_compare(&self, base_sha: String, head_sha: String, files: Vec<ForgeCompareFile>) {
        self.compares.lock().put((base_sha, head_sha), files);
    }

    pub fn get_file_diff(&self, base_sha: &str, head_sha: &str, path: &str) -> Option<FileDiff> {
        let mut cache = self.file_diffs.lock();
        let key = (base_sha.to_owned(), head_sha.to_owned(), path.to_owned());
        if let Some(diff) = cache.get(&key) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some(diff.clone())
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    pub fn put_file_diff(&self, base_sha: String, head_sha: String, path: String, diff: FileDiff) {
        self.file_diffs
            .lock()
            .put((base_sha, head_sha, path), diff);
    }

    pub fn clear(&self) {
        self.trees.lock().clear();
        self.blobs.lock().clear();
        self.compares.lock().clear();
        self.file_diffs.lock().clear();
    }
}
