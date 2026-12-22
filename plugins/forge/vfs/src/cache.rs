use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_core::FileDiff;
use githunk_plugin_forge_api::{ForgeCompareFile, ForgeTreeEntry};
use lru::LruCache;
use parking_lot::Mutex;

/// Maximum combined byte budget retained for cached Forge blobs and file diffs.
pub const MAX_SHA_CACHE_BYTES: usize = 32 * 1024 * 1024;
/// Individual blobs or diffs larger than this limit are not retained in cache.
pub const MAX_SHA_CACHE_ENTRY_BYTES: usize = 8 * 1024 * 1024;

/// Snapshot of cache hit/miss counters for telemetry and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
}

struct BudgetedLru<K, V> {
    lru: LruCache<K, (Arc<V>, usize)>,
    bytes: usize,
}

impl<K: std::hash::Hash + Eq, V> BudgetedLru<K, V> {
    fn new(cap: usize) -> Self {
        Self {
            lru: LruCache::new(NonZeroUsize::new(cap.max(1)).expect("non-zero cap")),
            bytes: 0,
        }
    }

    fn get(&mut self, key: &K) -> Option<Arc<V>> {
        self.lru.get(key).map(|(val, _)| Arc::clone(val))
    }

    fn put(&mut self, key: K, val: Arc<V>, entry_bytes: usize, max_bytes: usize) {
        if entry_bytes > MAX_SHA_CACHE_ENTRY_BYTES || entry_bytes > max_bytes {
            return;
        }
        if let Some((_, old_bytes)) = self.lru.pop(&key) {
            self.bytes = self.bytes.saturating_sub(old_bytes);
        }
        while self.bytes.saturating_add(entry_bytes) > max_bytes {
            let Some((_, (_, evicted_bytes))) = self.lru.pop_lru() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(evicted_bytes);
        }
        if let Some((_, (_, evicted_bytes))) = self.lru.push(key, (val, entry_bytes)) {
            self.bytes = self.bytes.saturating_sub(evicted_bytes);
        }
        self.bytes = self.bytes.saturating_add(entry_bytes);
    }

    fn clear(&mut self) {
        self.lru.clear();
        self.bytes = 0;
    }

    #[cfg(test)]
    fn byte_len(&self) -> usize {
        self.bytes
    }
}

fn estimate_file_diff_bytes(diff: &FileDiff) -> usize {
    diff.patch
        .len()
        .saturating_add(diff.full_patch.len())
        .saturating_add(diff.rows.len().saturating_mul(64))
        .saturating_add(diff.markdown_preview.as_ref().map_or(0, |s| s.len()))
        .saturating_add(diff.markdown_before.as_ref().map_or(0, |s| s.len()))
        .saturating_add(128)
}

fn estimate_compare_files_bytes(files: &[ForgeCompareFile]) -> usize {
    files.iter().fold(64usize, |acc, f| {
        acc.saturating_add(f.path.len())
            .saturating_add(f.previous_path.as_ref().map_or(0, String::len))
            .saturating_add(f.status.len())
            .saturating_add(f.patch.as_ref().map_or(0, String::len))
            .saturating_add(64)
    })
}

type CompareCache = Mutex<BudgetedLru<(String, String), Vec<ForgeCompareFile>>>;

/// Bounded in-memory LRU cache for immutable Git objects fetched from a Forge
/// API (trees keyed by commit/tree SHA, blobs keyed by `(sha, path)`, compare
/// file lists keyed by `(base_sha, head_sha)`, and computed full [`FileDiff`]s
/// keyed by `(base_sha, head_sha, path)`).
pub struct ImmutableShaCache {
    trees: Mutex<LruCache<String, Arc<Vec<ForgeTreeEntry>>>>,
    blobs: Mutex<BudgetedLru<(String, String), String>>,
    compares: CompareCache,
    file_diffs: Mutex<BudgetedLru<(String, String, String), FileDiff>>,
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
            blobs: Mutex::new(BudgetedLru::new(blob_cap)),
            compares: Mutex::new(BudgetedLru::new(compare_cap)),
            file_diffs: Mutex::new(BudgetedLru::new(diff_cap)),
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

    pub fn get_tree(&self, sha: &str) -> Option<Arc<Vec<ForgeTreeEntry>>> {
        let mut cache = self.trees.lock();
        if let Some(entries) = cache.get(sha) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some(Arc::clone(entries))
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    pub fn put_tree(&self, sha: String, entries: Vec<ForgeTreeEntry>) {
        self.trees.lock().put(sha, Arc::new(entries));
    }

    pub fn get_blob(&self, sha: &str, path: &str) -> Option<Arc<String>> {
        let mut cache = self.blobs.lock();
        let key = (sha.to_owned(), path.to_owned());
        if let Some(content) = cache.get(&key) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some(content)
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    pub fn put_blob(&self, sha: String, path: String, content: String) {
        let bytes = content.len();
        self.blobs.lock().put(
            (sha, path),
            Arc::new(content),
            bytes,
            MAX_SHA_CACHE_BYTES / 2,
        );
    }

    pub fn get_compare(
        &self,
        base_sha: &str,
        head_sha: &str,
    ) -> Option<Arc<Vec<ForgeCompareFile>>> {
        let mut cache = self.compares.lock();
        let key = (base_sha.to_owned(), head_sha.to_owned());
        if let Some(files) = cache.get(&key) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some(files)
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    pub fn put_compare(&self, base_sha: String, head_sha: String, files: Vec<ForgeCompareFile>) {
        let bytes = estimate_compare_files_bytes(&files);
        self.compares.lock().put(
            (base_sha, head_sha),
            Arc::new(files),
            bytes,
            MAX_SHA_CACHE_BYTES / 4,
        );
    }

    pub fn get_file_diff(
        &self,
        base_sha: &str,
        head_sha: &str,
        path: &str,
    ) -> Option<Arc<FileDiff>> {
        let mut cache = self.file_diffs.lock();
        let key = (base_sha.to_owned(), head_sha.to_owned(), path.to_owned());
        if let Some(diff) = cache.get(&key) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some(diff)
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    pub fn put_file_diff(&self, base_sha: String, head_sha: String, path: String, diff: FileDiff) {
        let bytes = estimate_file_diff_bytes(&diff);
        self.file_diffs.lock().put(
            (base_sha, head_sha, path),
            Arc::new(diff),
            bytes,
            MAX_SHA_CACHE_BYTES / 2,
        );
    }

    pub fn clear(&self) {
        self.trees.lock().clear();
        self.blobs.lock().clear();
        self.compares.lock().clear();
        self.file_diffs.lock().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immutable_sha_cache_evicts_lru_entries_and_clears() {
        let cache = ImmutableShaCache::new(2, 2, 2);
        cache.put_blob("sha1".into(), "a.rs".into(), "one".into());
        cache.put_blob("sha2".into(), "b.rs".into(), "two".into());
        assert_eq!(
            cache
                .get_blob("sha1", "a.rs")
                .as_deref()
                .map(String::as_str),
            Some("one")
        );
        cache.put_blob("sha3".into(), "c.rs".into(), "three".into());
        assert_eq!(cache.get_blob("sha2", "b.rs"), None);
        assert_eq!(
            cache
                .get_blob("sha1", "a.rs")
                .as_deref()
                .map(String::as_str),
            Some("one")
        );
        assert_eq!(
            cache
                .get_blob("sha3", "c.rs")
                .as_deref()
                .map(String::as_str),
            Some("three")
        );
        cache.clear();
        assert_eq!(cache.get_blob("sha1", "a.rs"), None);
    }

    #[test]
    fn immutable_sha_cache_enforces_byte_budget_and_skips_oversized_entries() {
        let cache = ImmutableShaCache::new(2, 16, 2);
        let oversized = "x".repeat(MAX_SHA_CACHE_ENTRY_BYTES + 1);
        cache.put_blob("big".into(), "big.bin".into(), oversized);
        assert_eq!(cache.get_blob("big", "big.bin"), None);

        let chunk = "a".repeat(6 * 1024 * 1024);
        cache.put_blob("s1".into(), "1".into(), chunk.clone());
        cache.put_blob("s2".into(), "2".into(), chunk.clone());
        cache.put_blob("s3".into(), "3".into(), chunk);
        assert!(cache.blobs.lock().byte_len() <= MAX_SHA_CACHE_BYTES / 2);
        assert_eq!(cache.get_blob("s1", "1"), None);
    }

    #[test]
    fn immutable_sha_cache_enforces_byte_budget_on_compares() {
        let cache = ImmutableShaCache::new(2, 16, 16);
        let mk_compare = |patch_len: usize| {
            vec![ForgeCompareFile {
                path: "file.rs".into(),
                previous_path: None,
                status: "modified".into(),
                additions: 1,
                deletions: 0,
                patch: Some("p".repeat(patch_len)),
            }]
        };
        cache.put_compare("b1".into(), "h1".into(), mk_compare(3 * 1024 * 1024));
        cache.put_compare("b2".into(), "h2".into(), mk_compare(3 * 1024 * 1024));
        cache.put_compare("b3".into(), "h3".into(), mk_compare(3 * 1024 * 1024));
        assert!(cache.compares.lock().byte_len() <= MAX_SHA_CACHE_BYTES / 4);
        assert_eq!(cache.get_compare("b1", "h1"), None);
        assert!(cache.get_compare("b3", "h3").is_some());
    }
}
