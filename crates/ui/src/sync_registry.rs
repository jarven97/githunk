use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use web_time::{Instant, SystemTime, UNIX_EPOCH};

pub const MAX_CONCURRENT_BG_FETCHES: usize = 3;
/// Initial exponential backoff duration (2 minutes) after a background fetch
/// fails or times out, preventing deleted/unreachable repositories from
/// repeatedly occupying the `BackgroundFetch` pool on every auto-refresh tick.
pub const AUTO_FETCH_BACKOFF_BASE_SECS: u64 = 120;
/// Maximum exponential backoff duration (30 minutes) for failing auto-fetches.
pub const AUTO_FETCH_BACKOFF_MAX_SECS: u64 = 1_800;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncTrigger {
    Auto,
    Manual,
    HubBatch,
}

impl SyncTrigger {
    pub fn shows_manual_indicator(self) -> bool {
        matches!(self, Self::Manual | Self::HubBatch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncBeginOutcome {
    Started,
    PromotedToManual,
    AlreadyInFlight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnqueueOutcome {
    Queued,
    UpgradedPending,
    AlreadyActiveOrQueued,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingFetchRequest {
    pub repo_id: String,
    pub repo_path: PathBuf,
    pub fetch_worktree_path: PathBuf,
    pub trigger: SyncTrigger,
    pub hub_scan_generation: Option<u64>,
    /// Unix timestamp (seconds) captured when the request was enqueued, used to
    /// anchor periodic `Auto` fetch cadence to the tick time rather than the
    /// completion time (preventing network latency from skipping the next tick).
    pub enqueued_at_unix: i64,
}

#[derive(Clone, Debug)]
pub struct RepoSyncEntry {
    pub trigger: Option<SyncTrigger>,
    pub pending_trigger: Option<SyncTrigger>,
    pub uses_bg_slot: bool,
    pub started_at: Option<Instant>,
    pub last_error: Option<String>,
    pub consecutive_failures: u32,
    pub auto_backoff_until_unix: Option<i64>,
    /// Pauses periodic `Auto` background fetches after a Git transport
    /// authentication failure until a manual sync succeeds.
    pub auth_paused: bool,
}

/// Builds an ephemeral deduplication key for manual submodule refreshes from an
/// already-normalized `git_dir` path so submodule fetches never collide with
/// or occupy the parent repository's persistent `repo_id`.
pub fn submodule_sync_key_from_normalized(canonical_git_dir: &Path) -> String {
    format!("sub:{}", canonical_git_dir.display())
}

/// Central repository sync registry and sliding-window background fetch queue
/// keyed by persistent `repo_id` (`r_<8hex>`) for root repositories and
/// ephemeral `sub:<canonical_git_dir>` keys for manual submodule refreshes.
///
/// Priority model:
/// - `Manual`: runs immediately on `GitExecutorPool::Interactive`; if the repo
///   is running in background, promotes it in place (`Auto/HubBatch -> Manual`);
///   if queued in `pending_queue`, dequeues it immediately so it starts right away.
/// - `HubBatch`: inserted ahead of all `Auto` requests in `pending_queue`
///   (preserving FIFO order among `HubBatch` items).
/// - `Auto`: appended to the back of `pending_queue` (FIFO).
///
/// Sliding window: at most `MAX_CONCURRENT_BG_FETCHES` (3) background fetches
/// run concurrently. Whenever any background fetch finishes, callers invoke
/// `pop_next_runnable` to immediately fill the freed slot without waiting for
/// slower repositories.
#[derive(Clone, Debug, Default)]
pub struct RepoSyncRegistry {
    entries: HashMap<String, RepoSyncEntry>,
    pending_queue: VecDeque<PendingFetchRequest>,
    in_flight_bg_count: usize,
}

impl RepoSyncRegistry {
    /// Begins an immediate sync (used for `Manual` interactive fetches and
    /// ephemeral submodule fetches). If the target `repo_id` is currently
    /// queued in `pending_queue`, removes it from the queue and starts it
    /// immediately without consuming a background concurrency slot.
    pub fn try_begin(&mut self, repo_id: &str, trigger: SyncTrigger) -> SyncBeginOutcome {
        let now = Instant::now();
        if trigger == SyncTrigger::Manual {
            self.remove_pending(repo_id);
        }
        if let Some(entry) = self.entries.get_mut(repo_id) {
            match entry.trigger {
                None => {
                    entry.trigger = Some(trigger);
                    entry.pending_trigger = None;
                    entry.uses_bg_slot = false;
                    entry.started_at = Some(now);
                    entry.last_error = None;
                    return SyncBeginOutcome::Started;
                }
                Some(SyncTrigger::Auto | SyncTrigger::HubBatch)
                    if trigger == SyncTrigger::Manual =>
                {
                    entry.trigger = Some(SyncTrigger::Manual);
                    entry.last_error = None;
                    return SyncBeginOutcome::PromotedToManual;
                }
                Some(_) => return SyncBeginOutcome::AlreadyInFlight,
            }
        }
        self.entries.insert(
            repo_id.to_owned(),
            RepoSyncEntry {
                trigger: Some(trigger),
                pending_trigger: None,
                uses_bg_slot: false,
                started_at: Some(now),
                last_error: None,
                consecutive_failures: 0,
                auto_backoff_until_unix: None,
                auth_paused: false,
            },
        );
        SyncBeginOutcome::Started
    }

    /// Enqueues a background fetch (`Auto` or `HubBatch`) into the sliding-window
    /// scheduler queue with priority ordering and deduplication.
    pub fn enqueue_background(
        &mut self,
        repo_id: String,
        repo_path: PathBuf,
        fetch_worktree_path: Option<PathBuf>,
        trigger: SyncTrigger,
        hub_scan_generation: Option<u64>,
    ) -> EnqueueOutcome {
        debug_assert!(
            matches!(trigger, SyncTrigger::Auto | SyncTrigger::HubBatch),
            "only Auto and HubBatch belong in the background queue"
        );
        let fetch_worktree_path = fetch_worktree_path.unwrap_or_else(|| repo_path.clone());
        let enqueued_at_unix = now_unix_secs();
        if let Some(entry) = self.entries.get_mut(&repo_id) {
            if entry.trigger.is_some() {
                return EnqueueOutcome::AlreadyActiveOrQueued;
            }
            if let Some(existing_pending) = entry.pending_trigger {
                if existing_pending == SyncTrigger::Auto && trigger == SyncTrigger::HubBatch {
                    entry.pending_trigger = Some(SyncTrigger::HubBatch);
                    self.remove_pending_from_deque(&repo_id);
                    self.insert_pending_by_priority(PendingFetchRequest {
                        repo_id,
                        repo_path,
                        fetch_worktree_path,
                        trigger: SyncTrigger::HubBatch,
                        hub_scan_generation,
                        enqueued_at_unix,
                    });
                    return EnqueueOutcome::UpgradedPending;
                }
                return EnqueueOutcome::AlreadyActiveOrQueued;
            }
            entry.pending_trigger = Some(trigger);
        } else {
            self.entries.insert(
                repo_id.clone(),
                RepoSyncEntry {
                    trigger: None,
                    pending_trigger: Some(trigger),
                    uses_bg_slot: false,
                    started_at: None,
                    last_error: None,
                    consecutive_failures: 0,
                    auto_backoff_until_unix: None,
                    auth_paused: false,
                },
            );
        }
        self.insert_pending_by_priority(PendingFetchRequest {
            repo_id,
            repo_path,
            fetch_worktree_path,
            trigger,
            hub_scan_generation,
            enqueued_at_unix,
        });
        EnqueueOutcome::Queued
    }

    /// Pops the next highest-priority pending background fetch if a sliding-window
    /// concurrency slot (`< MAX_CONCURRENT_BG_FETCHES`) is available.
    pub fn pop_next_runnable(&mut self) -> Option<PendingFetchRequest> {
        if self.in_flight_bg_count >= MAX_CONCURRENT_BG_FETCHES {
            return None;
        }
        let req = self.pending_queue.pop_front()?;
        let now = Instant::now();
        let entry = self
            .entries
            .entry(req.repo_id.clone())
            .or_insert_with(|| RepoSyncEntry {
                trigger: None,
                pending_trigger: None,
                uses_bg_slot: false,
                started_at: None,
                last_error: None,
                consecutive_failures: 0,
                auto_backoff_until_unix: None,
                auth_paused: false,
            });
        entry.trigger = Some(req.trigger);
        entry.pending_trigger = None;
        entry.uses_bg_slot = true;
        entry.started_at = Some(now);
        entry.last_error = None;
        self.in_flight_bg_count += 1;
        Some(req)
    }

    /// Cancels all queued (not yet started) `HubBatch` requests, clearing their
    /// pending markers and returning them so the UI can reset loading indicators.
    pub fn cancel_pending_hub_batch(&mut self) -> Vec<PendingFetchRequest> {
        let mut cancelled = Vec::new();
        let mut retained = VecDeque::with_capacity(self.pending_queue.len());
        while let Some(req) = self.pending_queue.pop_front() {
            if req.trigger == SyncTrigger::HubBatch {
                if let Some(entry) = self.entries.get_mut(&req.repo_id)
                    && entry.pending_trigger == Some(SyncTrigger::HubBatch)
                {
                    entry.pending_trigger = None;
                }
                cancelled.push(req);
            } else {
                retained.push_back(req);
            }
        }
        self.pending_queue = retained;
        cancelled
    }

    /// Marks an in-flight sync as completed, releases its background concurrency
    /// slot if it held one, updates exponential auto-fetch backoff state, and
    /// returns the final effective trigger (which may have been promoted to
    /// `Manual` while running).
    pub fn finish(&mut self, repo_id: &str, error: Option<String>) -> Option<SyncTrigger> {
        self.finish_at(repo_id, error, now_unix_secs())
    }

    /// Deterministic timestamp variant of [`Self::finish`], updating
    /// exponential backoff on failure (2m -> 4m -> 8m -> 16m -> 30m) and
    /// resetting backoff on success.
    pub fn finish_at(
        &mut self,
        repo_id: &str,
        error: Option<String>,
        now_unix: i64,
    ) -> Option<SyncTrigger> {
        let entry = self.entries.get_mut(repo_id)?;
        let final_trigger = entry.trigger.take();
        if entry.uses_bg_slot {
            entry.uses_bg_slot = false;
            self.in_flight_bg_count = self.in_flight_bg_count.saturating_sub(1);
        }
        entry.started_at = None;
        if let Some(ref err_text) = error {
            entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
            if githunk_git_types::is_git_auth_error_stderr(err_text) {
                entry.auth_paused = true;
            }
            let shift = entry.consecutive_failures.saturating_sub(1).min(4);
            let backoff_secs = AUTO_FETCH_BACKOFF_BASE_SECS
                .saturating_mul(1u64 << shift)
                .min(AUTO_FETCH_BACKOFF_MAX_SECS);
            entry.auto_backoff_until_unix = Some(now_unix.saturating_add(backoff_secs as i64));
        } else {
            entry.consecutive_failures = 0;
            entry.auto_backoff_until_unix = None;
            entry.auth_paused = false;
        }
        entry.last_error = error;
        final_trigger
    }

    /// Returns `true` while automatic periodic fetches for `repo_id` should be
    /// deferred due to prior failures, timeouts, or an unresolved transport
    /// authentication error.
    pub fn is_auto_backed_off(&self, repo_id: &str, now_unix: i64) -> bool {
        self.entries.get(repo_id).is_some_and(|entry| {
            entry.auth_paused
                || entry
                    .auto_backoff_until_unix
                    .is_some_and(|until| now_unix < until)
        })
    }

    pub fn is_auth_paused(&self, repo_id: &str) -> bool {
        self.entries
            .get(repo_id)
            .is_some_and(|entry| entry.auth_paused)
    }

    pub fn consecutive_failures(&self, repo_id: &str) -> u32 {
        self.entries
            .get(repo_id)
            .map_or(0, |entry| entry.consecutive_failures)
    }

    pub fn is_syncing(&self, repo_id: &str) -> bool {
        self.entries
            .get(repo_id)
            .is_some_and(|entry| entry.trigger.is_some() || entry.pending_trigger.is_some())
    }

    pub fn is_manual_syncing(&self, repo_id: &str) -> bool {
        self.entries
            .get(repo_id)
            .and_then(|entry| entry.trigger.or(entry.pending_trigger))
            .is_some_and(SyncTrigger::shows_manual_indicator)
    }

    pub fn is_any_hub_batch_syncing(&self) -> bool {
        self.entries.values().any(|entry| {
            entry.trigger == Some(SyncTrigger::HubBatch)
                || entry.pending_trigger == Some(SyncTrigger::HubBatch)
        })
    }

    pub fn has_pending_hub_batch(&self) -> bool {
        self.pending_queue
            .iter()
            .any(|req| req.trigger == SyncTrigger::HubBatch)
    }

    pub fn last_error(&self, repo_id: &str) -> Option<&str> {
        self.entries
            .get(repo_id)
            .and_then(|entry| entry.last_error.as_deref())
    }

    #[cfg(test)]
    pub fn in_flight_bg_count(&self) -> usize {
        self.in_flight_bg_count
    }

    #[cfg(test)]
    pub fn pending_len(&self) -> usize {
        self.pending_queue.len()
    }

    fn remove_pending(&mut self, repo_id: &str) -> bool {
        let removed = self.remove_pending_from_deque(repo_id);
        if removed && let Some(entry) = self.entries.get_mut(repo_id) {
            entry.pending_trigger = None;
        }
        removed
    }

    fn remove_pending_from_deque(&mut self, repo_id: &str) -> bool {
        if let Some(pos) = self
            .pending_queue
            .iter()
            .position(|req| req.repo_id == repo_id)
        {
            self.pending_queue.remove(pos);
            true
        } else {
            false
        }
    }

    fn insert_pending_by_priority(&mut self, req: PendingFetchRequest) {
        match req.trigger {
            SyncTrigger::HubBatch => {
                // Insert after existing HubBatch items, ahead of all Auto items.
                let insert_at = self
                    .pending_queue
                    .iter()
                    .position(|existing| existing.trigger == SyncTrigger::Auto)
                    .unwrap_or(self.pending_queue.len());
                self.pending_queue.insert(insert_at, req);
            }
            SyncTrigger::Auto | SyncTrigger::Manual => {
                self.pending_queue.push_back(req);
            }
        }
    }
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelativeSyncTime {
    Never,
    JustNow,
    Minutes(u64),
    Hours(u64),
    Days(u64),
}

pub fn classify_relative_sync_time(
    last_fetched_at: Option<i64>,
    now_secs: i64,
) -> RelativeSyncTime {
    let Some(last) = last_fetched_at else {
        return RelativeSyncTime::Never;
    };
    let elapsed = now_secs.saturating_sub(last).max(0) as u64;
    if elapsed < 60 {
        RelativeSyncTime::JustNow
    } else if elapsed < 3_600 {
        RelativeSyncTime::Minutes(elapsed / 60)
    } else if elapsed < 86_400 {
        RelativeSyncTime::Hours(elapsed / 3_600)
    } else {
        RelativeSyncTime::Days(elapsed / 86_400)
    }
}

pub fn format_relative_sync_time(last_fetched_at: Option<i64>, now_secs: i64) -> String {
    match classify_relative_sync_time(last_fetched_at, now_secs) {
        RelativeSyncTime::Never => crate::t!("sync.never").to_string(),
        RelativeSyncTime::JustNow => crate::t!("sync.just_now").to_string(),
        RelativeSyncTime::Minutes(count) => {
            crate::t!("sync.minutes_ago", count = count).to_string()
        }
        RelativeSyncTime::Hours(count) => crate::t!("sync.hours_ago", count = count).to_string(),
        RelativeSyncTime::Days(count) => crate::t!("sync.days_ago", count = count).to_string(),
    }
}

pub fn summarize_sync_error(raw: &str) -> String {
    let first_line = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_else(|| raw.trim());
    const MAX_CHARS: usize = 120;
    if first_line.chars().count() > MAX_CHARS {
        let truncated: String = first_line.chars().take(MAX_CHARS).collect();
        format!("{truncated}…")
    } else {
        first_line.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_promotes_auto_to_manual_in_place_and_prevents_duplicates() {
        let mut reg = RepoSyncRegistry::default();
        assert!(!reg.is_syncing("r_12345678"));

        assert_eq!(
            reg.enqueue_background(
                "r_12345678".into(),
                PathBuf::from("/tmp/repo1"),
                None,
                SyncTrigger::Auto,
                None,
            ),
            EnqueueOutcome::Queued
        );
        let popped = reg.pop_next_runnable().expect("pop auto");
        assert_eq!(popped.repo_id, "r_12345678");
        assert_eq!(popped.fetch_worktree_path, PathBuf::from("/tmp/repo1"));
        assert_eq!(reg.in_flight_bg_count(), 1);
        assert!(reg.is_syncing("r_12345678"));
        assert!(!reg.is_manual_syncing("r_12345678"));

        // Duplicate auto is rejected.
        assert_eq!(
            reg.enqueue_background(
                "r_12345678".into(),
                PathBuf::from("/tmp/repo1"),
                None,
                SyncTrigger::Auto,
                None,
            ),
            EnqueueOutcome::AlreadyActiveOrQueued
        );

        // Manual while auto is in flight promotes in place.
        assert_eq!(
            reg.try_begin("r_12345678", SyncTrigger::Manual),
            SyncBeginOutcome::PromotedToManual
        );
        assert!(reg.is_manual_syncing("r_12345678"));

        // Duplicate manual is rejected.
        assert_eq!(
            reg.try_begin("r_12345678", SyncTrigger::Manual),
            SyncBeginOutcome::AlreadyInFlight
        );

        // Finishing returns the promoted Manual trigger and releases the bg slot.
        assert_eq!(reg.finish("r_12345678", None), Some(SyncTrigger::Manual));
        assert_eq!(reg.in_flight_bg_count(), 0);
        assert!(!reg.is_syncing("r_12345678"));
        assert!(!reg.is_manual_syncing("r_12345678"));
    }

    #[test]
    fn sliding_window_limits_concurrency_to_3_and_backfills_immediately() {
        let mut reg = RepoSyncRegistry::default();
        for idx in 0..5 {
            assert_eq!(
                reg.enqueue_background(
                    format!("r_{idx:08x}"),
                    PathBuf::from(format!("/tmp/repo-{idx}")),
                    None,
                    SyncTrigger::HubBatch,
                    Some(1),
                ),
                EnqueueOutcome::Queued
            );
        }
        assert_eq!(reg.pending_len(), 5);

        // First 3 start immediately; 4th waits because concurrency cap is 3.
        let r0 = reg.pop_next_runnable().unwrap();
        let r1 = reg.pop_next_runnable().unwrap();
        let r2 = reg.pop_next_runnable().unwrap();
        assert_eq!(r0.repo_id, "r_00000000");
        assert_eq!(r1.repo_id, "r_00000001");
        assert_eq!(r2.repo_id, "r_00000002");
        assert!(reg.pop_next_runnable().is_none());
        assert_eq!(reg.in_flight_bg_count(), MAX_CONCURRENT_BG_FETCHES);
        assert_eq!(reg.pending_len(), 2);

        // As soon as r1 finishes (even while r0 and r2 are still running), r3 backfills immediately.
        assert_eq!(reg.finish(&r1.repo_id, None), Some(SyncTrigger::HubBatch));
        assert_eq!(reg.in_flight_bg_count(), 2);
        let r3 = reg.pop_next_runnable().unwrap();
        assert_eq!(r3.repo_id, "r_00000003");
        assert_eq!(reg.in_flight_bg_count(), 3);
        assert_eq!(reg.pending_len(), 1);
    }

    #[test]
    fn priority_orders_manual_dequeue_ahead_of_hub_batch_ahead_of_auto() {
        let mut reg = RepoSyncRegistry::default();
        reg.enqueue_background(
            "r_auto1".into(),
            PathBuf::from("/a1"),
            None,
            SyncTrigger::Auto,
            None,
        );
        reg.enqueue_background(
            "r_auto2".into(),
            PathBuf::from("/a2"),
            None,
            SyncTrigger::Auto,
            None,
        );
        reg.enqueue_background(
            "r_hub1".into(),
            PathBuf::from("/h1"),
            None,
            SyncTrigger::HubBatch,
            Some(1),
        );
        reg.enqueue_background(
            "r_hub2".into(),
            PathBuf::from("/h2"),
            None,
            SyncTrigger::HubBatch,
            Some(1),
        );
        // Upgrading a pending Auto to HubBatch moves it ahead of remaining Auto items.
        assert_eq!(
            reg.enqueue_background(
                "r_auto2".into(),
                PathBuf::from("/a2"),
                None,
                SyncTrigger::HubBatch,
                Some(1),
            ),
            EnqueueOutcome::UpgradedPending
        );

        // Manual on a pending repo dequeues it immediately and runs without taking a bg slot.
        assert_eq!(
            reg.try_begin("r_hub2", SyncTrigger::Manual),
            SyncBeginOutcome::Started
        );
        assert_eq!(reg.in_flight_bg_count(), 0);
        assert_eq!(reg.pending_len(), 3);

        // Pop order for background slots: HubBatch (r_hub1, r_auto2) before Auto (r_auto1).
        assert_eq!(reg.pop_next_runnable().unwrap().repo_id, "r_hub1");
        assert_eq!(reg.pop_next_runnable().unwrap().repo_id, "r_auto2");
        assert_eq!(reg.pop_next_runnable().unwrap().repo_id, "r_auto1");
        assert!(reg.pop_next_runnable().is_none());
    }

    #[test]
    fn enqueue_background_preserves_custom_fetch_worktree_path() {
        let mut reg = RepoSyncRegistry::default();
        assert_eq!(
            reg.enqueue_background(
                "r_wt".into(),
                PathBuf::from("/repo/main"),
                Some(PathBuf::from("/repo/wt-feature")),
                SyncTrigger::Auto,
                None,
            ),
            EnqueueOutcome::Queued
        );
        let req = reg.pop_next_runnable().unwrap();
        assert_eq!(req.repo_path, PathBuf::from("/repo/main"));
        assert_eq!(req.fetch_worktree_path, PathBuf::from("/repo/wt-feature"));
    }

    #[test]
    fn cancel_pending_hub_batch_leaves_auto_and_in_flight_intact() {
        let mut reg = RepoSyncRegistry::default();
        for idx in 0..5 {
            reg.enqueue_background(
                format!("r_hub_{idx}"),
                PathBuf::from(format!("/hub/{idx}")),
                None,
                SyncTrigger::HubBatch,
                Some(7),
            );
        }
        reg.enqueue_background(
            "r_auto_0".into(),
            PathBuf::from("/auto/0"),
            None,
            SyncTrigger::Auto,
            None,
        );

        // Fill all 3 slots with HubBatch 0..3.
        for _ in 0..3 {
            assert!(reg.pop_next_runnable().is_some());
        }
        assert!(reg.has_pending_hub_batch());

        let cancelled = reg.cancel_pending_hub_batch();
        assert_eq!(cancelled.len(), 2);
        assert_eq!(cancelled[0].repo_id, "r_hub_3");
        assert_eq!(cancelled[1].repo_id, "r_hub_4");
        assert!(!reg.is_syncing("r_hub_3"));
        assert!(!reg.is_syncing("r_hub_4"));
        assert!(!reg.has_pending_hub_batch());
        // In-flight HubBatch and pending Auto are untouched.
        assert!(reg.is_any_hub_batch_syncing());
        assert!(reg.is_syncing("r_auto_0"));
        assert_eq!(reg.pending_len(), 1);
    }

    #[test]
    fn submodule_key_is_isolated_from_parent_repo_id() {
        let mut reg = RepoSyncRegistry::default();
        let sub_key = submodule_sync_key_from_normalized(Path::new("/tmp/parent/.git/modules/sub"));
        assert!(sub_key.starts_with("sub:"));

        assert_eq!(
            reg.try_begin(&sub_key, SyncTrigger::Manual),
            SyncBeginOutcome::Started
        );
        assert!(reg.is_manual_syncing(&sub_key));
        assert!(!reg.is_syncing("r_parent01"));
        assert_eq!(
            reg.try_begin("r_parent01", SyncTrigger::Auto),
            SyncBeginOutcome::Started
        );
        assert_eq!(reg.finish(&sub_key, None), Some(SyncTrigger::Manual));
        assert!(reg.is_syncing("r_parent01"));
    }

    #[test]
    fn registry_tracks_last_error_and_clears_on_restart() {
        let mut reg = RepoSyncRegistry::default();
        assert_eq!(
            reg.try_begin("r_aaaaaaaa", SyncTrigger::Manual),
            SyncBeginOutcome::Started
        );
        assert_eq!(
            reg.finish("r_aaaaaaaa", Some("timed out after 45s".into())),
            Some(SyncTrigger::Manual)
        );
        assert_eq!(reg.last_error("r_aaaaaaaa"), Some("timed out after 45s"));

        assert_eq!(
            reg.try_begin("r_aaaaaaaa", SyncTrigger::Manual),
            SyncBeginOutcome::Started
        );
        assert_eq!(reg.last_error("r_aaaaaaaa"), None);
    }

    #[test]
    fn classify_relative_sync_time_handles_all_buckets_and_clock_rollback() {
        assert_eq!(
            classify_relative_sync_time(None, 10_000),
            RelativeSyncTime::Never
        );
        assert_eq!(
            classify_relative_sync_time(Some(10_000), 10_000),
            RelativeSyncTime::JustNow
        );
        assert_eq!(
            classify_relative_sync_time(Some(10_500), 10_000),
            RelativeSyncTime::JustNow
        );
        assert_eq!(
            classify_relative_sync_time(Some(9_941), 10_000),
            RelativeSyncTime::JustNow
        );
        assert_eq!(
            classify_relative_sync_time(Some(9_940), 10_000),
            RelativeSyncTime::Minutes(1)
        );
        assert_eq!(
            classify_relative_sync_time(Some(6_400), 10_000),
            RelativeSyncTime::Hours(1)
        );
        assert_eq!(
            classify_relative_sync_time(Some(10_000 - 172_800), 10_000),
            RelativeSyncTime::Days(2)
        );
    }

    #[test]
    fn summarize_sync_error_picks_first_non_empty_line_and_truncates() {
        assert_eq!(
            summarize_sync_error("\n  fatal: Authentication failed\nmore details"),
            "fatal: Authentication failed"
        );
        let long = "x".repeat(150);
        let summary = summarize_sync_error(&long);
        assert_eq!(summary.chars().count(), 121);
        assert!(summary.ends_with('…'));
    }

    #[test]
    fn auto_fetch_backoff_scales_exponentially_and_resets_on_success() {
        let mut reg = RepoSyncRegistry::default();
        let repo_id = "r_backoff1";
        let expected_delays = [120_i64, 240, 480, 960, 1800, 1800];
        let mut now = 10_000_i64;

        for (idx, delay) in expected_delays.into_iter().enumerate() {
            assert_eq!(
                reg.enqueue_background(
                    repo_id.into(),
                    PathBuf::from("/tmp/failing"),
                    None,
                    SyncTrigger::Auto,
                    None,
                ),
                EnqueueOutcome::Queued
            );
            assert!(reg.pop_next_runnable().is_some());
            assert_eq!(
                reg.finish_at(repo_id, Some("exit 128".into()), now),
                Some(SyncTrigger::Auto)
            );
            assert_eq!(reg.consecutive_failures(repo_id), (idx + 1) as u32);
            assert!(reg.is_auto_backed_off(repo_id, now));
            assert!(reg.is_auto_backed_off(repo_id, now + delay - 1));
            assert!(!reg.is_auto_backed_off(repo_id, now + delay));
            now += delay;
        }

        // Manual fetch bypasses backoff and clears it on success.
        assert_eq!(
            reg.try_begin(repo_id, SyncTrigger::Manual),
            SyncBeginOutcome::Started
        );
        assert_eq!(reg.finish_at(repo_id, None, now), Some(SyncTrigger::Manual));
        assert_eq!(reg.consecutive_failures(repo_id), 0);
        assert!(!reg.is_auto_backed_off(repo_id, now));
    }

    #[test]
    fn auth_failure_pauses_auto_fetch_until_manual_sync_succeeds() {
        let mut reg = RepoSyncRegistry::default();
        let repo_id = "r_auth0001";
        let now = 20_000_i64;

        assert_eq!(
            reg.enqueue_background(
                repo_id.into(),
                PathBuf::from("/auth-repo"),
                None,
                SyncTrigger::Auto,
                None,
            ),
            EnqueueOutcome::Queued
        );
        let _ = reg.pop_next_runnable().unwrap();
        assert_eq!(
            reg.finish_at(
                repo_id,
                Some("git@github.com: Permission denied (publickey).".into()),
                now,
            ),
            Some(SyncTrigger::Auto)
        );
        assert!(reg.is_auth_paused(repo_id));
        // Even far beyond the max exponential backoff window, auto fetch stays paused.
        assert!(reg.is_auto_backed_off(repo_id, now + 86_400));

        // A subsequent manual sync that succeeds clears the auth pause.
        assert_eq!(
            reg.try_begin(repo_id, SyncTrigger::Manual),
            SyncBeginOutcome::Started
        );
        assert_eq!(
            reg.finish_at(repo_id, None, now + 86_401),
            Some(SyncTrigger::Manual)
        );
        assert!(!reg.is_auth_paused(repo_id));
        assert!(!reg.is_auto_backed_off(repo_id, now + 86_401));
    }
}
