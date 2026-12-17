//! Per-repository concurrency gate keyed by canonicalized `common_dir`.
//!
//! Linked worktrees share the same Git object store and ref database under
//! `common_dir`. Background read scans (snapshots, commit history walks)
//! acquire a shared read lock so multiple reads run concurrently without
//! blocking each other, while mutating Git operations (`commit`, `checkout`,
//! `rebase`, `pull`, `stage`, `stash`, etc.) acquire an exclusive write lock
//! so they never race with background scans or trigger spurious `.git/index.lock`
//! collisions.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use parking_lot::{Mutex, RwLock};

use crate::CancellationToken;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MutationGateMetrics {
    pub read_acquisitions: u64,
    pub write_acquisitions: u64,
    pub tracked_repositories: usize,
}

/// Process-wide per-repository read/write concurrency gate.
const CANONICAL_PATH_CACHE_CAP: usize = 128;

pub struct MutationGate {
    locks: Mutex<HashMap<PathBuf, Arc<RwLock<()>>>>,
    canonical_paths: Mutex<HashMap<PathBuf, PathBuf>>,
    read_acquisitions: AtomicU64,
    write_acquisitions: AtomicU64,
}

impl Default for MutationGate {
    fn default() -> Self {
        Self::new()
    }
}

impl MutationGate {
    pub fn new() -> Self {
        Self {
            locks: Mutex::new(HashMap::new()),
            canonical_paths: Mutex::new(HashMap::new()),
            read_acquisitions: AtomicU64::new(0),
            write_acquisitions: AtomicU64::new(0),
        }
    }

    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<MutationGate> = OnceLock::new();
        GLOBAL.get_or_init(MutationGate::new)
    }

    fn canonical_key(&self, common_dir: &Path) -> PathBuf {
        if let Some(cached) = self.canonical_paths.lock().get(common_dir) {
            return cached.clone();
        }
        let resolved =
            std::fs::canonicalize(common_dir).unwrap_or_else(|_| common_dir.to_path_buf());
        let mut cache = self.canonical_paths.lock();
        if cache.len() >= CANONICAL_PATH_CACHE_CAP {
            cache.clear();
        }
        cache.insert(common_dir.to_path_buf(), resolved.clone());
        resolved
    }

    fn lock_for(&self, common_dir: &Path) -> Arc<RwLock<()>> {
        let key = self.canonical_key(common_dir);
        let mut guard = self.locks.lock();
        if !guard.contains_key(&key) && guard.len() >= CANONICAL_PATH_CACHE_CAP {
            guard.retain(|_, lock| Arc::strong_count(lock) > 1);
        }
        Arc::clone(
            guard
                .entry(key)
                .or_insert_with(|| Arc::new(RwLock::new(()))),
        )
    }

    /// Removes cached canonical path and lock state for `common_dir` if no thread
    /// currently holds an active lock handle for it.
    pub fn evict(&self, common_dir: &Path) {
        let cached_key = self.canonical_paths.lock().remove(common_dir);
        let key = cached_key
            .or_else(|| std::fs::canonicalize(common_dir).ok())
            .unwrap_or_else(|| common_dir.to_path_buf());
        let mut guard = self.locks.lock();
        if guard
            .get(&key)
            .is_some_and(|lock| Arc::strong_count(lock) == 1)
        {
            guard.remove(&key);
        }
    }

    /// Executes `f` while holding a shared read lock for `common_dir`.
    /// Multiple readers proceed concurrently; writers wait until active reads finish.
    pub fn with_read<R>(&self, common_dir: &Path, f: impl FnOnce() -> R) -> R {
        let lock = self.lock_for(common_dir);
        let _guard = lock.read();
        self.read_acquisitions.fetch_add(1, Ordering::Relaxed);
        f()
    }

    /// Attempts to execute `f` while holding a shared read lock for `common_dir`
    /// without blocking if an exclusive writer currently holds the lock.
    pub fn try_with_read<R>(&self, common_dir: &Path, f: impl FnOnce() -> R) -> Option<R> {
        let lock = self.lock_for(common_dir);
        let _guard = lock.try_read()?;
        self.read_acquisitions.fetch_add(1, Ordering::Relaxed);
        Some(f())
    }

    /// Executes `f` while holding a shared read lock for `common_dir`, polling
    /// `cancel` while waiting so a cancelled view/tab switch never strands a
    /// worker thread behind an active exclusive writer.
    pub fn with_read_cancellable<R>(
        &self,
        common_dir: &Path,
        cancel: &CancellationToken,
        f: impl FnOnce() -> R,
    ) -> Option<R> {
        let lock = self.lock_for(common_dir);
        let _guard = loop {
            if cancel.is_cancelled() {
                return None;
            }
            if let Some(guard) = lock.try_read_for(Duration::from_millis(25)) {
                break guard;
            }
        };
        if cancel.is_cancelled() {
            return None;
        }
        self.read_acquisitions.fetch_add(1, Ordering::Relaxed);
        Some(f())
    }

    /// Executes `f` while holding an exclusive write lock for `common_dir`.
    /// Serializes mutations against both other mutations and read scans.
    pub fn with_write<R>(&self, common_dir: &Path, f: impl FnOnce() -> R) -> R {
        let lock = self.lock_for(common_dir);
        let _guard = lock.write();
        self.write_acquisitions.fetch_add(1, Ordering::Relaxed);
        f()
    }

    pub fn metrics(&self) -> MutationGateMetrics {
        let tracked_repositories = self.locks.lock().len();
        MutationGateMetrics {
            read_acquisitions: self.read_acquisitions.load(Ordering::Relaxed),
            write_acquisitions: self.write_acquisitions.load(Ordering::Relaxed),
            tracked_repositories,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    use std::sync::atomic::AtomicUsize;
    use std::thread;

    #[test]
    fn concurrent_reads_do_not_block_each_other() {
        let gate = Arc::new(MutationGate::new());
        let repo = PathBuf::from("/tmp/githunk-gate-reads");
        let barrier = Arc::new(Barrier::new(2));

        let g1 = Arc::clone(&gate);
        let r1 = repo.clone();
        let b1 = Arc::clone(&barrier);
        let h1 = thread::spawn(move || {
            g1.with_read(&r1, || {
                b1.wait();
            });
        });

        let g2 = Arc::clone(&gate);
        let r2 = repo.clone();
        let b2 = Arc::clone(&barrier);
        let h2 = thread::spawn(move || {
            g2.with_read(&r2, || {
                b2.wait();
            });
        });

        h1.join().unwrap();
        h2.join().unwrap();
        let m = gate.metrics();
        assert_eq!(m.read_acquisitions, 2);
        assert_eq!(m.write_acquisitions, 0);
        assert_eq!(m.tracked_repositories, 1);
    }

    #[test]
    fn write_excludes_concurrent_reads_and_writes() {
        let gate = Arc::new(MutationGate::new());
        let repo = PathBuf::from("/tmp/githunk-gate-write-exclusive");
        let active_writers = Arc::new(AtomicUsize::new(0));
        let entered = Arc::new(Barrier::new(2));

        let g_write = Arc::clone(&gate);
        let r_write = repo.clone();
        let aw_write = Arc::clone(&active_writers);
        let entered_w = Arc::clone(&entered);
        let writer = thread::spawn(move || {
            g_write.with_write(&r_write, || {
                aw_write.fetch_add(1, Ordering::SeqCst);
                entered_w.wait();
                thread::sleep(Duration::from_millis(40));
                assert_eq!(aw_write.fetch_sub(1, Ordering::SeqCst), 1);
            });
        });

        entered.wait();
        let g_read = Arc::clone(&gate);
        let r_read = repo.clone();
        let aw_read = Arc::clone(&active_writers);
        let reader = thread::spawn(move || {
            g_read.with_read(&r_read, || {
                assert_eq!(
                    aw_read.load(Ordering::SeqCst),
                    0,
                    "reader must not enter while writer holds exclusive gate"
                );
            });
        });

        writer.join().unwrap();
        reader.join().unwrap();
        let m = gate.metrics();
        assert_eq!(m.read_acquisitions, 1);
        assert_eq!(m.write_acquisitions, 1);
    }

    #[test]
    fn distinct_repositories_do_not_block_each_other() {
        let gate = Arc::new(MutationGate::new());
        let repo_a = PathBuf::from("/tmp/githunk-gate-repo-a");
        let repo_b = PathBuf::from("/tmp/githunk-gate-repo-b");
        let barrier = Arc::new(Barrier::new(2));

        let g1 = Arc::clone(&gate);
        let b1 = Arc::clone(&barrier);
        let h1 = thread::spawn(move || {
            g1.with_write(&repo_a, || {
                b1.wait();
            });
        });

        let g2 = Arc::clone(&gate);
        let b2 = Arc::clone(&barrier);
        let h2 = thread::spawn(move || {
            g2.with_write(&repo_b, || {
                b2.wait();
            });
        });

        h1.join().unwrap();
        h2.join().unwrap();
        assert_eq!(gate.metrics().tracked_repositories, 2);
    }

    #[test]
    fn try_with_read_returns_none_while_write_lock_is_held_and_succeeds_on_other_repo() {
        let gate = Arc::new(MutationGate::new());
        let parent_repo = PathBuf::from("/tmp/githunk-gate-parent");
        let submodule_repo = PathBuf::from("/tmp/githunk-gate-parent/.git/modules/sub");
        let entered_write = Arc::new(Barrier::new(2));
        let release_write = Arc::new(Barrier::new(2));

        let g_write = Arc::clone(&gate);
        let p_write = parent_repo.clone();
        let entered = Arc::clone(&entered_write);
        let release = Arc::clone(&release_write);
        let writer = thread::spawn(move || {
            g_write.with_write(&p_write, || {
                entered.wait();
                release.wait();
            });
        });

        entered_write.wait();
        assert!(gate.try_with_read(&parent_repo, || 1).is_none());
        assert_eq!(gate.try_with_read(&submodule_repo, || 42), Some(42));
        release_write.wait();
        writer.join().unwrap();
        assert_eq!(gate.try_with_read(&parent_repo, || 7), Some(7));
    }

    #[test]
    fn evict_removes_idle_lock_but_preserves_held_lock() {
        let gate = Arc::new(MutationGate::new());
        let idle_repo = PathBuf::from("/tmp/githunk-gate-idle");
        let held_repo = PathBuf::from("/tmp/githunk-gate-held");

        assert_eq!(gate.with_read(&idle_repo, || 1), 1);
        assert_eq!(gate.metrics().tracked_repositories, 1);
        gate.evict(&idle_repo);
        assert_eq!(gate.metrics().tracked_repositories, 0);

        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let gate_bg = Arc::clone(&gate);
        let held_bg = held_repo.clone();
        let entered_bg = Arc::clone(&entered);
        let release_bg = Arc::clone(&release);
        let writer = thread::spawn(move || {
            gate_bg.with_write(&held_bg, || {
                entered_bg.wait();
                release_bg.wait();
            });
        });

        entered.wait();
        gate.evict(&held_repo);
        assert_eq!(gate.metrics().tracked_repositories, 1);
        assert!(gate.try_with_read(&held_repo, || 1).is_none());

        release.wait();
        writer.join().unwrap();
        gate.evict(&held_repo);
        assert_eq!(gate.metrics().tracked_repositories, 0);
    }

    #[test]
    fn with_read_cancellable_aborts_while_write_lock_is_held() {
        let gate = Arc::new(MutationGate::new());
        let repo = PathBuf::from("/tmp/githunk-gate-cancellable");
        let entered_write = Arc::new(Barrier::new(2));
        let release_write = Arc::new(Barrier::new(2));

        let g_write = Arc::clone(&gate);
        let r_write = repo.clone();
        let entered = Arc::clone(&entered_write);
        let release = Arc::clone(&release_write);
        let writer = thread::spawn(move || {
            g_write.with_write(&r_write, || {
                entered.wait();
                release.wait();
            });
        });

        entered_write.wait();
        let cancel = CancellationToken::new();
        let cancel_trigger = cancel.clone();
        let g_read = Arc::clone(&gate);
        let r_read = repo.clone();
        let reader = thread::spawn(move || g_read.with_read_cancellable(&r_read, &cancel, || 42));

        thread::sleep(Duration::from_millis(40));
        cancel_trigger.cancel();
        assert_eq!(reader.join().unwrap(), None);
        assert_eq!(gate.metrics().read_acquisitions, 0);

        release_write.wait();
        writer.join().unwrap();

        let fresh_cancel = CancellationToken::new();
        assert_eq!(
            gate.with_read_cancellable(&repo, &fresh_cancel, || 99),
            Some(99)
        );
    }

    #[test]
    fn canonical_path_cache_bounds_entries() {
        let gate = MutationGate::new();
        for idx in 0..=CANONICAL_PATH_CACHE_CAP + 8 {
            let path = PathBuf::from(format!("/tmp/githunk-gate-cap-{idx}"));
            let _ = gate.canonical_key(&path);
        }
        assert!(gate.canonical_paths.lock().len() <= CANONICAL_PATH_CACHE_CAP);
    }
}
