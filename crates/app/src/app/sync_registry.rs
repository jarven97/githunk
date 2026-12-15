use std::collections::HashMap;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SyncTrigger {
    Auto,
    Manual,
    HubBatch,
}

impl SyncTrigger {
    pub(crate) fn shows_manual_indicator(self) -> bool {
        matches!(self, Self::Manual | Self::HubBatch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SyncBeginOutcome {
    Started,
    PromotedToManual,
    AlreadyInFlight,
}

#[derive(Clone, Debug)]
pub(crate) struct RepoSyncEntry {
    pub(crate) trigger: Option<SyncTrigger>,
    pub(crate) started_at: Option<Instant>,
    pub(crate) last_error: Option<String>,
}

/// Central repository sync registry keyed by persistent `repo_id` (`r_<8hex>`).
///
/// Coordinates fetch/sync state across the active Repo Tab toolbar, Hub cards,
/// Command Palette, and background auto-fetch so:
/// - the same repository (including multiple linked worktrees) never runs two
///   concurrent fetches,
/// - clicking manual Refresh while a background auto-fetch is in flight promotes
///   that operation in place (`Auto -> Manual`) instead of spawning a second fetch,
/// - submodule views stay isolated because their fetches are not keyed under the
///   parent repository's `repo_id`.
#[derive(Clone, Debug, Default)]
pub(crate) struct RepoSyncRegistry {
    entries: HashMap<String, RepoSyncEntry>,
}

impl RepoSyncRegistry {
    pub(crate) fn try_begin(&mut self, repo_id: &str, trigger: SyncTrigger) -> SyncBeginOutcome {
        let now = Instant::now();
        if let Some(entry) = self.entries.get_mut(repo_id) {
            match entry.trigger {
                None => {
                    entry.trigger = Some(trigger);
                    entry.started_at = Some(now);
                    entry.last_error = None;
                    return SyncBeginOutcome::Started;
                }
                Some(SyncTrigger::Auto) if trigger == SyncTrigger::Manual => {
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
                started_at: Some(now),
                last_error: None,
            },
        );
        SyncBeginOutcome::Started
    }

    /// Marks an in-flight sync as completed and returns the final effective
    /// trigger (which may have been promoted from `Auto` to `Manual` while
    /// running).
    pub(crate) fn finish(
        &mut self,
        repo_id: &str,
        error: Option<String>,
    ) -> Option<SyncTrigger> {
        let entry = self.entries.get_mut(repo_id)?;
        let final_trigger = entry.trigger.take();
        entry.started_at = None;
        entry.last_error = error;
        final_trigger
    }

    pub(crate) fn is_syncing(&self, repo_id: &str) -> bool {
        self.entries
            .get(repo_id)
            .is_some_and(|entry| entry.trigger.is_some())
    }

    pub(crate) fn is_manual_syncing(&self, repo_id: &str) -> bool {
        self.entries
            .get(repo_id)
            .and_then(|entry| entry.trigger)
            .is_some_and(SyncTrigger::shows_manual_indicator)
    }

    pub(crate) fn is_any_hub_batch_syncing(&self) -> bool {
        self.entries
            .values()
            .any(|entry| entry.trigger == Some(SyncTrigger::HubBatch))
    }
}

pub(crate) fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_promotes_auto_to_manual_in_place_and_prevents_duplicates() {
        let mut reg = RepoSyncRegistry::default();
        assert!(!reg.is_syncing("r_12345678"));

        assert_eq!(
            reg.try_begin("r_12345678", SyncTrigger::Auto),
            SyncBeginOutcome::Started
        );
        assert!(reg.is_syncing("r_12345678"));
        assert!(!reg.is_manual_syncing("r_12345678"));

        // Duplicate auto is rejected.
        assert_eq!(
            reg.try_begin("r_12345678", SyncTrigger::Auto),
            SyncBeginOutcome::AlreadyInFlight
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

        // Finishing returns the promoted Manual trigger.
        assert_eq!(
            reg.finish("r_12345678", None),
            Some(SyncTrigger::Manual)
        );
        assert!(!reg.is_syncing("r_12345678"));
        assert!(!reg.is_manual_syncing("r_12345678"));
    }

    #[test]
    fn registry_tracks_hub_batch_and_clears_error_on_restart() {
        let mut reg = RepoSyncRegistry::default();
        assert!(!reg.is_any_hub_batch_syncing());

        assert_eq!(
            reg.try_begin("r_aaaaaaaa", SyncTrigger::HubBatch),
            SyncBeginOutcome::Started
        );
        assert!(reg.is_any_hub_batch_syncing());
        assert!(reg.is_manual_syncing("r_aaaaaaaa"));

        assert_eq!(
            reg.finish("r_aaaaaaaa", Some("network timeout".into())),
            Some(SyncTrigger::HubBatch)
        );
        assert!(!reg.is_any_hub_batch_syncing());
        assert_eq!(
            reg.entries.get("r_aaaaaaaa").and_then(|e| e.last_error.as_deref()),
            Some("network timeout")
        );

        assert_eq!(
            reg.try_begin("r_aaaaaaaa", SyncTrigger::Manual),
            SyncBeginOutcome::Started
        );
        assert_eq!(
            reg.entries.get("r_aaaaaaaa").and_then(|e| e.last_error.as_deref()),
            None
        );
    }
}
