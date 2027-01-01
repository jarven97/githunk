use std::any::Any;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread;

use futures::channel::oneshot;
use parking_lot::Mutex;

type Task = Box<dyn FnOnce() + Send + 'static>;

pub use crate::cancellation::GithunkExecutorPool;

/// One replaceable queue slot for coalescing rapid superseded requests (such as
/// clicking through commits or files quickly).
///
/// If a request is already queued in the executor and has not yet started,
/// submitting a newer task replaces the pending closure in place without
/// consuming another worker slot. Already-running work is unaffected and should
/// cooperate with cancellation tokens.
#[derive(Clone, Default)]
pub struct LatestTaskSlot(Arc<Mutex<Option<Task>>>);

impl LatestTaskSlot {
    pub fn new() -> Self {
        Self::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GithunkExecutorMetrics {
    pub worker_task_panics: u64,
    pub superseded_tasks: u64,
    pub completed_tasks: u64,
}

struct PoolCounters {
    panics: AtomicU64,
    superseded: AtomicU64,
    completed: AtomicU64,
}

impl PoolCounters {
    const fn new() -> Self {
        Self {
            panics: AtomicU64::new(0),
            superseded: AtomicU64::new(0),
            completed: AtomicU64::new(0),
        }
    }

    fn snapshot(&self) -> GithunkExecutorMetrics {
        GithunkExecutorMetrics {
            worker_task_panics: self.panics.load(Ordering::Relaxed),
            superseded_tasks: self.superseded.load(Ordering::Relaxed),
            completed_tasks: self.completed.load(Ordering::Relaxed),
        }
    }
}

struct WorkerPool {
    tx: Mutex<mpsc::Sender<Task>>,
    name: &'static str,
    counters: Arc<PoolCounters>,
    _threads: Vec<thread::JoinHandle<()>>,
}

impl WorkerPool {
    fn new(name: &'static str, threads: usize, counters: Arc<PoolCounters>) -> Self {
        let (tx, rx) = mpsc::channel::<Task>();
        let rx = Arc::new(Mutex::new(rx));
        let mut handles = Vec::with_capacity(threads);
        for ix in 0..threads.max(1) {
            let rx = Arc::clone(&rx);
            let counters = Arc::clone(&counters);
            match thread::Builder::new()
                .name(format!("{name}-{ix}"))
                .spawn(move || worker_loop(rx, counters))
            {
                Ok(handle) => handles.push(handle),
                Err(err) => {
                    githunk_logger::app_log::warn(
                        "executor",
                        "spawn-worker-failed",
                        format!("pool={name} index={ix} err={err}"),
                    );
                }
            }
        }
        if handles.is_empty() {
            githunk_logger::app_log::warn(
                "executor",
                "pool-empty",
                format!(
                    "failed to spawn any worker thread for pool '{name}'; tasks will fail fast"
                ),
            );
        }
        Self {
            tx: Mutex::new(tx),
            name,
            counters,
            _threads: handles,
        }
    }

    fn try_spawn(&self, task: Task) -> bool {
        let sent = self.tx.lock().send(task).is_ok();
        if !sent {
            githunk_logger::app_log::warn(
                "executor",
                "enqueue-failed",
                format!("pool={} channel disconnected", self.name),
            );
        }
        sent
    }

    fn spawn_latest(&self, slot: &LatestTaskSlot, task: Task) -> bool {
        let already_queued = slot.0.lock().replace(task).is_some();
        if already_queued {
            self.counters.superseded.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        let queued = slot.clone();
        let sent = self.try_spawn(Box::new(move || {
            // Take the latest task before running and drop the lock immediately
            // so a newer request arriving during execution can re-enqueue cleanly.
            let task = queued.0.lock().take();
            if let Some(task) = task {
                task();
            }
        }));
        if !sent {
            let _ = slot.0.lock().take();
        }
        false
    }

    #[cfg(test)]
    fn join(mut self) {
        let (disconnected, _) = mpsc::channel();
        drop(std::mem::replace(&mut *self.tx.lock(), disconnected));
        for handle in self._threads.drain(..) {
            handle.join().expect("git executor worker thread panicked");
        }
    }
}

fn worker_loop(rx: Arc<Mutex<mpsc::Receiver<Task>>>, counters: Arc<PoolCounters>) {
    loop {
        let task = {
            let rx = rx.lock();
            rx.recv()
        };
        match task {
            Ok(task) => {
                if let Err(payload) = panic::catch_unwind(AssertUnwindSafe(task)) {
                    record_worker_panic(payload.as_ref(), &counters);
                } else {
                    counters.completed.fetch_add(1, Ordering::Relaxed);
                }
            }
            Err(_) => break,
        }
    }
}

fn panic_payload_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

fn record_worker_panic(payload: &(dyn Any + Send), counters: &PoolCounters) {
    let total = counters.panics.fetch_add(1, Ordering::Relaxed) + 1;
    let current = thread::current();
    let name = current.name().unwrap_or("<unnamed>");
    let message = panic_payload_message(payload);
    githunk_logger::app_log::warn(
        "executor",
        "worker-panic",
        format!("thread={name} total_panics={total} panic={message}"),
    );
}

pub fn interactive_worker_threads() -> usize {
    thread::available_parallelism()
        .map(|n| if n.get() >= 4 { 2 } else { 1 })
        .unwrap_or(1)
}

pub fn repo_load_worker_threads() -> usize {
    thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(2, 4))
        .unwrap_or(2)
}

pub fn diff_worker_threads() -> usize {
    thread::available_parallelism()
        .map(|n| (n.get() / 4).clamp(1, 2))
        .unwrap_or(1)
}

pub fn background_fetch_worker_threads() -> usize {
    3
}

pub fn background_history_worker_threads() -> usize {
    thread::available_parallelism()
        .map(|n| (n.get() / 4).clamp(1, 2))
        .unwrap_or(1)
}

/// Bounded worker count for CPU-bound diff/syntax compute tasks, capped at 4
/// threads so background highlighting never saturates all CPU cores.
pub fn compute_worker_threads() -> usize {
    thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(2, 4))
        .unwrap_or(2)
}

/// Process-wide isolated thread pools for Git CLI, `gix`, and CPU-bound compute.
///
/// Initialize via [`init_githunk_executor`] on the `main()` thread before GPUI
/// dispatches work onto macOS GCD queues so all worker threads inherit an
/// unmasked signal mask (`SIGCHLD` unblocked).
pub struct GithunkExecutor {
    interactive: WorkerPool,
    repo_load: WorkerPool,
    diff_and_metadata: WorkerPool,
    background_fetch: WorkerPool,
    background_history: WorkerPool,
    compute: WorkerPool,
    counters: Arc<PoolCounters>,
}

static GLOBAL_EXECUTOR: OnceLock<GithunkExecutor> = OnceLock::new();

/// Explicitly initializes the global [`GithunkExecutor`] on the calling thread.
///
/// Must be called from `main()` so every worker thread inherits a clean
/// unmasked signal mask on macOS. Calling it multiple times is a safe no-op.
pub fn init_githunk_executor() -> &'static GithunkExecutor {
    GLOBAL_EXECUTOR.get_or_init(GithunkExecutor::new_default)
}

impl GithunkExecutor {
    pub fn global() -> &'static Self {
        init_githunk_executor()
    }

    fn new_default() -> Self {
        let interactive_n = interactive_worker_threads();
        let repo_load_n = repo_load_worker_threads();
        let diff_n = diff_worker_threads();
        let bg_fetch_n = background_fetch_worker_threads();
        let bg_history_n = background_history_worker_threads();
        let compute_n = compute_worker_threads();
        githunk_logger::app_log::info(
            "executor",
            "init",
            format!(
                "interactive={interactive_n} repo_load={repo_load_n} diff={diff_n} bg_fetch={bg_fetch_n} bg_history={bg_history_n} compute={compute_n}"
            ),
        );
        Self::with_all_thread_counts(interactive_n, repo_load_n, diff_n, bg_fetch_n, bg_history_n)
    }

    pub fn with_thread_counts(
        interactive: usize,
        repo_load: usize,
        diff_and_metadata: usize,
    ) -> Self {
        Self::with_all_thread_counts(
            interactive,
            repo_load,
            diff_and_metadata,
            background_fetch_worker_threads(),
            background_history_worker_threads(),
        )
    }

    pub fn with_all_thread_counts(
        interactive: usize,
        repo_load: usize,
        diff_and_metadata: usize,
        background_fetch: usize,
        background_history: usize,
    ) -> Self {
        let counters = Arc::new(PoolCounters::new());
        Self {
            interactive: WorkerPool::new(
                GithunkExecutorPool::Interactive.name(),
                interactive,
                Arc::clone(&counters),
            ),
            repo_load: WorkerPool::new(
                GithunkExecutorPool::RepoLoad.name(),
                repo_load,
                Arc::clone(&counters),
            ),
            diff_and_metadata: WorkerPool::new(
                GithunkExecutorPool::DiffAndMetadata.name(),
                diff_and_metadata,
                Arc::clone(&counters),
            ),
            background_fetch: WorkerPool::new(
                GithunkExecutorPool::BackgroundFetch.name(),
                background_fetch,
                Arc::clone(&counters),
            ),
            background_history: WorkerPool::new(
                GithunkExecutorPool::BackgroundHistory.name(),
                background_history,
                Arc::clone(&counters),
            ),
            compute: WorkerPool::new(
                GithunkExecutorPool::Compute.name(),
                compute_worker_threads(),
                Arc::clone(&counters),
            ),
            counters,
        }
    }

    fn pool(&self, pool: GithunkExecutorPool) -> &WorkerPool {
        match pool {
            GithunkExecutorPool::Interactive => &self.interactive,
            GithunkExecutorPool::RepoLoad => &self.repo_load,
            GithunkExecutorPool::DiffAndMetadata => &self.diff_and_metadata,
            GithunkExecutorPool::BackgroundFetch => &self.background_fetch,
            GithunkExecutorPool::BackgroundHistory => &self.background_history,
            GithunkExecutorPool::Compute => &self.compute,
        }
    }

    pub fn metrics(&self) -> GithunkExecutorMetrics {
        self.counters.snapshot()
    }

    pub fn spawn(&self, pool: GithunkExecutorPool, task: impl FnOnce() + Send + 'static) -> bool {
        self.pool(pool).try_spawn(Box::new(task))
    }

    pub fn spawn_oneshot<T: Send + 'static>(
        &self,
        pool: GithunkExecutorPool,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> oneshot::Receiver<T> {
        let (tx, rx) = oneshot::channel();
        let queued = self.spawn(pool, move || {
            if tx.is_canceled() {
                return;
            }
            let result = task();
            let _ = tx.send(result);
        });
        if !queued {
            // Returning a receiver whose sender was dropped immediately surfaces
            // `oneshot::Canceled` to the caller without hanging.
        }
        rx
    }

    /// Enqueues `task` into `slot`, replacing any queued-but-unstarted task in
    /// the same slot. Returns `true` if a queued task was superseded.
    pub fn spawn_latest(
        &self,
        pool: GithunkExecutorPool,
        slot: &LatestTaskSlot,
        task: impl FnOnce() + Send + 'static,
    ) -> bool {
        self.pool(pool).spawn_latest(slot, Box::new(task))
    }

    /// Like [`Self::spawn_latest`], bridging the result back through a
    /// `futures::channel::oneshot::Receiver`. Any superseded request's receiver
    /// resolves to `Err(oneshot::Canceled)`.
    pub fn spawn_latest_oneshot<T: Send + 'static>(
        &self,
        pool: GithunkExecutorPool,
        slot: &LatestTaskSlot,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> oneshot::Receiver<T> {
        let (tx, rx) = oneshot::channel();
        self.spawn_latest(pool, slot, move || {
            if tx.is_canceled() {
                return;
            }
            let result = task();
            let _ = tx.send(result);
        });
        rx
    }

    #[cfg(test)]
    fn join(self) {
        self.interactive.join();
        self.repo_load.join();
        self.diff_and_metadata.join();
        self.background_fetch.join();
        self.background_history.join();
        self.compute.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    #[test]
    fn latest_slot_coalesces_rapid_submissions_without_blocking_other_slots() {
        let executor = GithunkExecutor::with_thread_counts(1, 1, 1);
        let (release_tx, release_rx) = mpsc::channel();
        let (started_tx, started_rx) = mpsc::channel();
        executor.spawn(GithunkExecutorPool::DiffAndMetadata, move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let slot = LatestTaskSlot::new();
        let executed = Arc::new(AtomicUsize::new(0));
        let (done_tx, done_rx) = mpsc::channel();
        for value in 0..50usize {
            let tx = done_tx.clone();
            let executed = Arc::clone(&executed);
            executor.spawn_latest(GithunkExecutorPool::DiffAndMetadata, &slot, move || {
                executed.fetch_add(1, Ordering::Relaxed);
                let _ = tx.send(value);
            });
        }

        let other_slot = LatestTaskSlot::new();
        let other_tx = done_tx.clone();
        executor.spawn_latest(
            GithunkExecutorPool::DiffAndMetadata,
            &other_slot,
            move || {
                let _ = other_tx.send(999);
            },
        );

        let _ = release_tx.send(());
        let first = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let second = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first, 49);
        assert_eq!(second, 999);
        assert_eq!(executed.load(Ordering::Relaxed), 1);
        assert!(executor.metrics().superseded_tasks >= 49);
        executor.join();
    }

    #[test]
    fn latest_slot_oneshot_cancels_superseded_receivers_and_returns_latest() {
        let executor = GithunkExecutor::with_thread_counts(1, 1, 1);
        let (release_tx, release_rx) = mpsc::channel();
        let (started_tx, started_rx) = mpsc::channel();
        executor.spawn(GithunkExecutorPool::DiffAndMetadata, move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let slot = LatestTaskSlot::new();
        let rx_old =
            executor.spawn_latest_oneshot(GithunkExecutorPool::DiffAndMetadata, &slot, || 1);
        let rx_new =
            executor.spawn_latest_oneshot(GithunkExecutorPool::DiffAndMetadata, &slot, || 2);
        let _ = release_tx.send(());

        assert!(futures::executor::block_on(rx_old).is_err());
        assert_eq!(futures::executor::block_on(rx_new), Ok(2));
        executor.join();
    }

    #[test]
    fn worker_recovers_from_panic_and_keeps_serving_subsequent_tasks() {
        let executor = GithunkExecutor::with_thread_counts(1, 1, 1);
        let counters = Arc::clone(&executor.counters);
        executor.spawn(GithunkExecutorPool::Interactive, || {
            panic!("deliberate executor worker panic test");
        });
        let rx = executor.spawn_oneshot(GithunkExecutorPool::Interactive, || 42usize);
        assert_eq!(futures::executor::block_on(rx), Ok(42));
        // Join workers before reading metrics so `counters.completed` is updated
        // after the oneshot sender wakes this thread.
        executor.join();
        let metrics = counters.snapshot();
        assert_eq!(metrics.worker_task_panics, 1);
        assert!(metrics.completed_tasks >= 1);
    }

    #[test]
    fn interactive_pool_is_isolated_from_blocked_repo_load_pool() {
        let executor = GithunkExecutor::with_thread_counts(1, 1, 1);
        let (release_tx, release_rx) = mpsc::channel();
        let (started_tx, started_rx) = mpsc::channel();
        executor.spawn(GithunkExecutorPool::RepoLoad, move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let rx = executor.spawn_oneshot(GithunkExecutorPool::Interactive, || "interactive-ok");
        assert_eq!(futures::executor::block_on(rx), Ok("interactive-ok"));
        let _ = release_tx.send(());
        executor.join();
    }

    #[test]
    fn repo_load_pool_is_isolated_from_blocked_background_history_pool() {
        let executor = GithunkExecutor::with_all_thread_counts(1, 1, 1, 1, 1);
        let (release_tx, release_rx) = mpsc::channel();
        let (started_tx, started_rx) = mpsc::channel();
        executor.spawn(GithunkExecutorPool::BackgroundHistory, move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let rx = executor.spawn_oneshot(GithunkExecutorPool::RepoLoad, || "repo-load-ok");
        assert_eq!(futures::executor::block_on(rx), Ok("repo-load-ok"));
        let _ = release_tx.send(());
        executor.join();
    }

    #[test]
    fn repo_load_pool_serves_independent_submodule_while_main_repo_is_write_locked() {
        use crate::{CancellationToken, MutationGate};
        use std::path::PathBuf;
        use std::sync::Barrier;

        assert!(repo_load_worker_threads() >= 2);
        let executor = GithunkExecutor::with_thread_counts(1, repo_load_worker_threads(), 1);
        let gate = Arc::new(MutationGate::new());
        let main_repo = PathBuf::from("/tmp/githunk-pool-main-repo");
        let submodule_repo = PathBuf::from("/tmp/githunk-pool-main-repo/.git/modules/sub");

        let entered_write = Arc::new(Barrier::new(2));
        let release_write = Arc::new(Barrier::new(2));
        let g_write = Arc::clone(&gate);
        let m_write = main_repo.clone();
        let entered = Arc::clone(&entered_write);
        let release = Arc::clone(&release_write);
        let writer = thread::spawn(move || {
            g_write.with_write(&m_write, || {
                entered.wait();
                release.wait();
            });
        });
        entered_write.wait();

        let main_cancel = CancellationToken::new();
        let main_cancel_worker = main_cancel.clone();
        let (main_started_tx, main_started_rx) = mpsc::channel();
        let g_main = Arc::clone(&gate);
        let m_read = main_repo.clone();
        let main_rx = executor.spawn_oneshot(GithunkExecutorPool::RepoLoad, move || {
            let _ = main_started_tx.send(());
            g_main.with_read_cancellable(&m_read, &main_cancel_worker, || "main-loaded")
        });
        main_started_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();

        let sub_cancel = CancellationToken::new();
        let g_sub = Arc::clone(&gate);
        let s_read = submodule_repo.clone();
        let (sub_done_tx, sub_done_rx) = mpsc::channel();
        executor.spawn(GithunkExecutorPool::RepoLoad, move || {
            let result = g_sub.with_read_cancellable(&s_read, &sub_cancel, || "submodule-loaded");
            let _ = sub_done_tx.send(result);
        });
        assert_eq!(
            sub_done_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            Some("submodule-loaded")
        );

        main_cancel.cancel();
        assert_eq!(futures::executor::block_on(main_rx), Ok(None));

        release_write.wait();
        writer.join().unwrap();
        executor.join();
    }

    #[test]
    fn compute_pool_is_isolated_from_blocked_diff_pool() {
        let executor = GithunkExecutor::with_thread_counts(1, 1, 1);
        let (release_tx, release_rx) = mpsc::channel();
        let (started_tx, started_rx) = mpsc::channel();
        executor.spawn(GithunkExecutorPool::DiffAndMetadata, move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let rx = executor.spawn_oneshot(GithunkExecutorPool::Compute, || "compute-ok");
        assert_eq!(futures::executor::block_on(rx), Ok("compute-ok"));
        let _ = release_tx.send(());
        executor.join();
    }

    #[test]
    fn global_executor_worker_can_run_git_subprocess() {
        let executor = init_githunk_executor();
        let rx = executor.spawn_oneshot(GithunkExecutorPool::Interactive, || {
            std::process::Command::new("git")
                .arg("--version")
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        });
        let version = futures::executor::block_on(rx).unwrap().unwrap();
        assert!(version.contains("git version"));
    }
}
