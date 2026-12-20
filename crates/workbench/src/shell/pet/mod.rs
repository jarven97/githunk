mod runtime;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use githunk_pet::{
    PetActivityDay, PetActivityScope, PetActivitySummary, PetGitEvent, PetHabitatMode,
    PetRepoAlertState, PetSpecies, PetWanderZone, PetWorkspaceContext, compute_pet_growth,
};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PetRuntimeFastKey {
    win_w_bits: u32,
    win_h_bits: u32,
    rem_scale_bits: u32,
    is_busy: bool,
    modal_open: bool,
    review_viewed: u32,
    review_total: u32,
    active_tab_id: Option<u64>,
    active_tab_generation: u64,
    changes_ptr: usize,
    changes_len: usize,
    merge_head_present: bool,
    rebase_in_progress: bool,
    bisect_in_progress: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetRuntimeSyncKey {
    fast: PetRuntimeFastKey,
    raw_busy_label: Option<String>,
    busy_label: Option<String>,
    workspace: PetWorkspaceContext,
}

impl AppShell {
    pub fn sync_pet_controller_settings(&self, cx: &mut Context<Self>) {
        let next = self.settings_form.settings.pet.clone();
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.sync_settings(next, cx);
        });
    }

    pub fn recompute_pet_growth(&mut self, cx: &mut Context<Self>) {
        let today = Local::now().date_naive();
        let prev_total_commits = self.pet_growth.total_commits;
        let snapshot = compute_pet_growth(
            &self.pet_activity_summary,
            &self.settings_form.settings.pet,
            today,
        );
        let unlocked_new = self.settings_form.settings.pet.merge_unlocks(&snapshot);
        self.pet_growth = snapshot.clone();
        if unlocked_new {
            self.save_settings();
            self.sync_pet_controller_settings(cx);
        }
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.set_growth(snapshot, cx);
            if prev_total_commits > 0 && unlocked_new {
                ctrl.trigger_git_event(PetGitEvent::LevelUpOrUnlock, cx);
            }
        });
    }

    pub fn update_pet_activity_summary(
        &mut self,
        summary: PetActivitySummary,
        cx: &mut Context<Self>,
    ) {
        if self.pet_activity_summary == summary {
            return;
        }
        self.pet_activity_summary = summary.clone();
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.set_activity_summary(summary, cx);
        });
        self.recompute_pet_growth(cx);
    }
}

/// Compact per-repository activity digest retained in memory for the desktop pet.
///
/// Storing pre-aggregated daily commit counts, early-bird/night-owl totals, and
/// active ISO weeks avoids keeping full `RepoActivityHeaderScan` commit arrays
/// for every open and recent repository in RAM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetRepoActivityDigest {
    pub refs_fingerprint: u64,
    pub days: Vec<(NaiveDate, u32)>,
    pub early_bird_commits: u32,
    pub night_owl_commits: u32,
    pub active_weeks: Vec<(i32, u32)>,
}

/// In-memory per-repository activity digest cache keyed by `common_dir` and
/// `refs_fingerprint` so unchanged repositories skip loading disk caches or
/// spawning `git log`, without retaining raw commit arrays in memory.
#[derive(Clone, Default)]
pub struct PetActivityHeaderCache {
    pub branch_scope: Option<githunk_core::ActivityBranchScope>,
    pub use_mailmap: bool,
    pub date_basis: githunk_activity::ActivityDateBasis,
    pub author_alias_groups: Vec<githunk_activity::AuthorAliasGroupConfig>,
    pub self_emails: Vec<String>,
    pub local_offset_secs: i64,
    pub repos: HashMap<PathBuf, PetRepoActivityDigest>,
}

const PET_ACTIVITY_REFRESH_DEBOUNCE: Duration = Duration::from_millis(300);

pub fn digest_repo_activity_scan(
    scan: &githunk_core::RepoActivityHeaderScan,
    resolver: &githunk_activity::AuthorIdentityResolver,
    date_basis: githunk_activity::ActivityDateBasis,
    local_offset_secs: i64,
) -> PetRepoActivityDigest {
    let author_is_me: Vec<bool> = scan
        .authors
        .iter()
        .map(|raw| resolver.resolve(&raw.name, &raw.email).is_me)
        .collect();
    let any_me = author_is_me.iter().any(|&v| v);

    let mut day_counts: BTreeMap<NaiveDate, u32> = BTreeMap::new();
    let mut active_weeks: HashSet<(i32, u32)> = HashSet::new();
    let mut early_bird_commits: u32 = 0;
    let mut night_owl_commits: u32 = 0;

    for commit in &scan.commits {
        if commit.is_merge {
            continue;
        }
        if any_me
            && !author_is_me
                .get(commit.author_ix as usize)
                .copied()
                .unwrap_or(false)
        {
            continue;
        }
        let ts = match date_basis {
            githunk_activity::ActivityDateBasis::AuthorDate => commit.authored_ts,
            githunk_activity::ActivityDateBasis::CommitterDate => commit.committed_ts,
        };
        let Some(dt) = DateTime::from_timestamp(ts.saturating_add(local_offset_secs), 0) else {
            continue;
        };
        let date = dt.date_naive();
        let hour = dt.hour();
        let minute = dt.minute();

        day_counts
            .entry(date)
            .and_modify(|count| *count = count.saturating_add(1))
            .or_insert(1);

        if (hour == 6) || (hour == 7) || (hour == 8 && minute <= 30) {
            early_bird_commits = early_bird_commits.saturating_add(1);
        }
        if !(3..23).contains(&hour) {
            night_owl_commits = night_owl_commits.saturating_add(1);
        }

        let iso = date.iso_week();
        active_weeks.insert((iso.year(), iso.week()));
    }

    let mut active_weeks: Vec<(i32, u32)> = active_weeks.into_iter().collect();
    active_weeks.sort_unstable();

    PetRepoActivityDigest {
        refs_fingerprint: scan.refs_fingerprint,
        days: day_counts.into_iter().collect(),
        early_bird_commits,
        night_owl_commits,
        active_weeks,
    }
}

pub fn merge_pet_activity_digests(
    digests: &[&PetRepoActivityDigest],
) -> githunk_pet::PetActivitySummary {
    let mut day_map: BTreeMap<NaiveDate, PetActivityDay> = BTreeMap::new();
    let mut weekly_repo_counts: HashMap<(i32, u32), usize> = HashMap::new();
    let mut early_bird_commits: u32 = 0;
    let mut night_owl_commits: u32 = 0;

    for digest in digests {
        for &(date, commits) in &digest.days {
            day_map
                .entry(date)
                .and_modify(|day| day.commits = day.commits.saturating_add(commits))
                .or_insert(PetActivityDay {
                    date,
                    commits,
                    insertions: 0,
                    deletions: 0,
                });
        }
        early_bird_commits = early_bird_commits.saturating_add(digest.early_bird_commits);
        night_owl_commits = night_owl_commits.saturating_add(digest.night_owl_commits);
        for &week in &digest.active_weeks {
            *weekly_repo_counts.entry(week).or_insert(0) += 1;
        }
    }

    let max_weekly_repos = weekly_repo_counts.values().copied().max().unwrap_or(0);

    PetActivitySummary {
        days: day_map.into_values().collect(),
        early_bird_commits,
        night_owl_commits,
        max_weekly_repos,
    }
}

pub async fn scan_pet_activity_with_cache_async(
    backend: &dyn githunk_backend::AsyncActivityBackend,
    cache_dir: Option<&Path>,
    open_paths: &[PathBuf],
    recent_paths: &[PathBuf],
    scope_repo: Option<&PathBuf>,
    prefs: &githunk_activity::ActivityPreferences,
    cache: &PetActivityHeaderCache,
) -> (
    githunk_pet::PetActivitySummary,
    PetActivityHeaderCache,
    usize,
) {
    scan_pet_activity_with_cache_impl(
        backend,
        cache_dir,
        open_paths,
        recent_paths,
        scope_repo,
        prefs,
        cache,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn scan_pet_activity_with_cache_impl(
    backend: &dyn githunk_backend::AsyncActivityBackend,
    cache_dir: Option<&Path>,
    open_paths: &[PathBuf],
    recent_paths: &[PathBuf],
    scope_repo: Option<&PathBuf>,
    prefs: &githunk_activity::ActivityPreferences,
    cache: &PetActivityHeaderCache,
    background_executor: Option<&gpui_kit::BackgroundExecutor>,
) -> (
    githunk_pet::PetActivitySummary,
    PetActivityHeaderCache,
    usize,
) {
    let batch = githunk_activity::scanner::resolve_repos_and_self_emails_async(
        backend,
        open_paths,
        recent_paths,
    )
    .await;
    let mut sorted_self_emails: Vec<String> = batch.self_emails.iter().cloned().collect();
    sorted_self_emails.sort_unstable();
    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());

    let reusable_repos = if cache.branch_scope.as_ref() == Some(&prefs.branch_scope)
        && cache.use_mailmap == prefs.use_mailmap
        && cache.date_basis == prefs.date_basis
        && cache.author_alias_groups == prefs.author_alias_groups
        && cache.self_emails == sorted_self_emails
        && cache.local_offset_secs == local_offset_secs
    {
        Some(&cache.repos)
    } else {
        None
    };

    let resolver = Arc::new(githunk_activity::AuthorIdentityResolver::new(
        &prefs.author_alias_groups,
        &batch.self_emails,
    ));

    let mut next_repos: HashMap<PathBuf, PetRepoActivityDigest> = HashMap::new();
    let mut active_common_dirs: Vec<PathBuf> = Vec::new();
    let mut rescanned_count = 0usize;

    for entry in batch.entries {
        let githunk_core::ActivityRepoStatus::Ready { context, .. } = entry.status else {
            continue;
        };
        let cached_digest = reusable_repos.and_then(|map| map.get(&context.common_dir));
        if let Some(target) = scope_repo
            && &context.common_dir != target
        {
            if let Some(digest) = cached_digest {
                next_repos.insert(context.common_dir.clone(), digest.clone());
            }
            continue;
        }

        let cached_fp = cached_digest.map(|digest| digest.refs_fingerprint);
        #[cfg(not(target_family = "wasm"))]
        let disk_scan = if cached_fp.is_none() {
            if let Some(dir) = cache_dir {
                if let Some(bg) = background_executor {
                    let dir = dir.to_path_buf();
                    let common_dir = context.common_dir.clone();
                    let scope = prefs.branch_scope.clone();
                    let use_mailmap = prefs.use_mailmap;
                    bg.spawn(async move {
                        githunk_activity::cache::load_headers_cache(
                            &dir,
                            &common_dir,
                            &scope,
                            use_mailmap,
                        )
                    })
                    .await
                } else {
                    githunk_activity::cache::load_headers_cache(
                        dir,
                        &context.common_dir,
                        &prefs.branch_scope,
                        prefs.use_mailmap,
                    )
                }
            } else {
                None
            }
        } else {
            None
        };
        #[cfg(target_family = "wasm")]
        let disk_scan: Option<githunk_core::RepoActivityHeaderScan> = {
            let _ = cache_dir;
            None
        };
        let effective_fp = cached_fp.or_else(|| disk_scan.as_ref().map(|s| s.refs_fingerprint));

        let scan_to_digest: Option<(githunk_core::RepoActivityHeaderScan, bool)> = match backend
            .scan_headers_incremental(
                context.clone(),
                prefs.branch_scope.clone(),
                prefs.use_mailmap,
                effective_fp,
            )
            .await
        {
            Ok(githunk_core::IncrementalHeaderScanOutcome::Unchanged) => {
                disk_scan.map(|scan| (scan, false))
            }
            Ok(githunk_core::IncrementalHeaderScanOutcome::Updated(fresh_scan)) => {
                Some((fresh_scan, true))
            }
            Err(_) => None,
        };

        if let Some((scan, save_to_disk)) = scan_to_digest {
            let digest = if let Some(bg) = background_executor {
                let resolver = Arc::clone(&resolver);
                let date_basis = prefs.date_basis;
                #[cfg(not(target_family = "wasm"))]
                let save_ctx = save_to_disk
                    .then(|| {
                        cache_dir.map(|dir| {
                            (
                                dir.to_path_buf(),
                                prefs.branch_scope.clone(),
                                prefs.use_mailmap,
                                context.common_dir.clone(),
                            )
                        })
                    })
                    .flatten();
                bg.spawn(async move {
                    #[cfg(not(target_family = "wasm"))]
                    if let Some((dir, scope, use_mailmap, common_dir)) = save_ctx
                        && let Err(error) = githunk_activity::cache::save_headers_cache(
                            &dir,
                            &scope,
                            use_mailmap,
                            &scan,
                        )
                    {
                        log::warn!(
                            "Failed to save activity headers cache for {}: {error}",
                            common_dir.display()
                        );
                    }
                    digest_repo_activity_scan(&scan, &resolver, date_basis, local_offset_secs)
                })
                .await
            } else {
                #[cfg(not(target_family = "wasm"))]
                if save_to_disk
                    && let Some(dir) = cache_dir
                    && let Err(error) = githunk_activity::cache::save_headers_cache(
                        dir,
                        &prefs.branch_scope,
                        prefs.use_mailmap,
                        &scan,
                    )
                {
                    log::warn!(
                        "Failed to save activity headers cache for {}: {error}",
                        context.common_dir.display()
                    );
                }
                #[cfg(target_family = "wasm")]
                let _ = save_to_disk;
                digest_repo_activity_scan(&scan, &resolver, prefs.date_basis, local_offset_secs)
            };
            next_repos.insert(context.common_dir.clone(), digest);
            active_common_dirs.push(context.common_dir);
            rescanned_count += 1;
        } else if let Some(digest) = cached_digest {
            next_repos.insert(context.common_dir.clone(), digest.clone());
            active_common_dirs.push(context.common_dir);
        }
    }

    let selected_digests: Vec<&PetRepoActivityDigest> = active_common_dirs
        .iter()
        .filter_map(|dir| next_repos.get(dir))
        .collect();
    let summary = merge_pet_activity_digests(&selected_digests);
    let next_cache = PetActivityHeaderCache {
        branch_scope: Some(prefs.branch_scope.clone()),
        use_mailmap: prefs.use_mailmap,
        date_basis: prefs.date_basis,
        author_alias_groups: prefs.author_alias_groups.clone(),
        self_emails: sorted_self_emails,
        local_offset_secs,
        repos: next_repos,
    };
    (summary, next_cache, rescanned_count)
}

impl AppShell {
    /// Refreshes the pet's commit activity summary immediately in the background
    /// without requiring the user to open the lazy `ActivityView` first.
    pub fn refresh_pet_activity_summary(&mut self, cx: &mut Context<Self>) {
        self.spawn_pet_activity_summary_refresh(None, cx);
    }

    /// Defers the initial startup pet activity scan so it does not compete with
    /// first-frame rendering and initial repository snapshot loading.
    pub fn schedule_startup_pet_activity_summary_refresh(&mut self, cx: &mut Context<Self>) {
        #[cfg(any(test, feature = "test-support"))]
        let delay = None;
        #[cfg(not(any(test, feature = "test-support")))]
        let delay = Some(Duration::from_secs(3));
        self.spawn_pet_activity_summary_refresh(delay, cx);
    }

    /// Coalesces rapid repository invalidations (stage/commit/push/snapshot bursts)
    /// before checking `refs_fingerprint` and rescanning only changed repositories.
    pub fn schedule_pet_activity_summary_refresh(&mut self, cx: &mut Context<Self>) {
        self.spawn_pet_activity_summary_refresh(Some(PET_ACTIVITY_REFRESH_DEBOUNCE), cx);
    }

    pub(crate) fn spawn_pet_activity_summary_refresh(
        &mut self,
        debounce: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.pet.species == PetSpecies::None {
            self.pet_activity_scan_task = None;
            return;
        }
        let Some(activity_backend) = self.services.activity.clone() else {
            self.pet_activity_scan_task = None;
            return;
        };
        let mut open_paths: Vec<PathBuf> = Vec::new();
        for tab in self.repository_tabs() {
            let tab_ref = tab.read(cx);
            if !tab_ref.origin.is_local() {
                continue;
            }
            open_paths.push(self.host.normalize_path(&tab_ref.root_repo_path));
            if !tab_ref.parent_stack.is_empty() {
                open_paths.push(tab_ref.active_worktree.clone());
            }
        }
        let recent_paths: Vec<PathBuf> = self
            .tab_state
            .workspaces
            .repositories()
            .iter()
            .filter(|entry| entry.origin.is_local())
            .map(|entry| entry.path.clone())
            .collect();
        if open_paths.is_empty() && recent_paths.is_empty() {
            self.pet_activity_scan_task = None;
            return;
        }
        let scope_repo = match self.settings_form.settings.pet.activity_scope {
            PetActivityScope::AllRepositories => None,
            PetActivityScope::CurrentRepository => self.active_tab().and_then(|tab| {
                let tab_ref = tab.read(cx);
                if !tab_ref.origin.is_local() {
                    return None;
                }
                tab_ref.common_dir.clone().or_else(|| {
                    tab_ref
                        .snapshot
                        .as_ref()
                        .map(|s| s.context.common_dir.clone())
                })
            }),
        };
        let prefs = self
            .settings_form
            .settings
            .activity
            .to_activity_preferences();
        let cache_dir = self.activity_cache_dir.clone();
        let cache = self.pet_activity_cache.clone();
        self.pet_activity_scan_gen = self.pet_activity_scan_gen.wrapping_add(1);
        let scan_gen = self.pet_activity_scan_gen;
        let app_weak = cx.weak_entity();
        self.pet_activity_scan_task = Some(cx.spawn(async move |_, cx| {
            if let Some(delay) = debounce {
                cx.background_executor().timer(delay).await;
            }
            let bg = cx.background_executor().clone();
            let (summary, next_cache, _rescanned) = scan_pet_activity_with_cache_impl(
                activity_backend.as_ref(),
                Some(cache_dir.as_path()),
                &open_paths,
                &recent_paths,
                scope_repo.as_ref(),
                &prefs,
                &cache,
                Some(&bg),
            )
            .await;
            app_weak
                .update(cx, |app, cx| {
                    app.pet_activity_cache = next_cache;
                    if app.pet_activity_scan_gen == scan_gen {
                        app.update_pet_activity_summary(summary, cx);
                    }
                })
                .ok();
        }));
    }
}
