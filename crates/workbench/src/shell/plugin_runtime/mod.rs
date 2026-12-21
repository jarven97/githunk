mod runtime;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use githunk_plugin_api::{
    ActivityDaySummary, ActivitySummaryScope, ActivitySummaryService, ActivitySummarySnapshot,
    GitOperationKind, WorkbenchEvent, WorkspaceAlertState,
};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PluginRuntimeFastKey {
    win_w_bits: u32,
    win_h_bits: u32,
    rem_scale_bits: u32,
    pub(crate) is_busy: bool,
    modal_open: bool,
    active_tab_id: Option<u64>,
    active_tab_generation: u64,
    changes_ptr: usize,
    changes_len: usize,
    merge_head_present: bool,
    rebase_in_progress: bool,
    bisect_in_progress: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RuntimeWorkspaceSnapshot {
    repo_name: Option<String>,
    alert_state: WorkspaceAlertState,
    conflict_count: usize,
    dirty_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginRuntimeSyncKey {
    pub(crate) fast: PluginRuntimeFastKey,
    raw_busy_label: Option<String>,
    busy_label: Option<String>,
    workspace: RuntimeWorkspaceSnapshot,
}

impl AppShell {
    pub fn update_activity_summary(
        &mut self,
        summary: ActivitySummarySnapshot,
        cx: &mut Context<Self>,
    ) {
        self.emit_plugin_event(WorkbenchEvent::ActivitySummaryUpdated { summary }, cx);
    }
}

/// Compact per-repository activity digest retained in memory for plugins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoActivityDigest {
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
pub struct ActivityHeaderCache {
    pub branch_scope: Option<githunk_core::ActivityBranchScope>,
    pub use_mailmap: bool,
    pub date_basis: githunk_activity::ActivityDateBasis,
    pub author_alias_groups: Vec<githunk_activity::AuthorAliasGroupConfig>,
    pub self_emails: Vec<String>,
    pub local_offset_secs: i64,
    pub repos: HashMap<PathBuf, RepoActivityDigest>,
}

#[cfg(not(any(test, feature = "test-support")))]
const ACTIVITY_SUMMARY_REFRESH_DEBOUNCE: Duration = Duration::from_millis(300);

pub fn digest_repo_activity_scan(
    scan: &githunk_core::RepoActivityHeaderScan,
    resolver: &githunk_activity::AuthorIdentityResolver,
    date_basis: githunk_activity::ActivityDateBasis,
    local_offset_secs: i64,
) -> RepoActivityDigest {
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

    RepoActivityDigest {
        refs_fingerprint: scan.refs_fingerprint,
        days: day_counts.into_iter().collect(),
        early_bird_commits,
        night_owl_commits,
        active_weeks,
    }
}

pub fn merge_activity_digests(
    digests: &[&RepoActivityDigest],
) -> ActivitySummarySnapshot {
    let mut day_map: BTreeMap<NaiveDate, ActivityDaySummary> = BTreeMap::new();
    let mut weekly_repo_counts: HashMap<(i32, u32), usize> = HashMap::new();
    let mut early_bird_commits: u32 = 0;
    let mut night_owl_commits: u32 = 0;

    for digest in digests {
        for &(date, commits) in &digest.days {
            day_map
                .entry(date)
                .and_modify(|day| day.commits = day.commits.saturating_add(commits))
                .or_insert(ActivityDaySummary {
                    year: date.year(),
                    month: date.month(),
                    day: date.day(),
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

    ActivitySummarySnapshot {
        days: day_map.into_values().collect(),
        early_bird_commits,
        night_owl_commits,
        max_weekly_repos,
    }
}

pub async fn scan_activity_summary_with_cache_async(
    backend: &dyn githunk_backend::AsyncActivityBackend,
    cache_dir: Option<&Path>,
    open_paths: &[PathBuf],
    recent_paths: &[PathBuf],
    scope_repo: Option<&PathBuf>,
    prefs: &githunk_activity::ActivityPreferences,
    cache: &ActivityHeaderCache,
) -> (ActivitySummarySnapshot, ActivityHeaderCache, usize) {
    scan_activity_summary_with_cache_impl(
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
async fn scan_activity_summary_with_cache_impl(
    backend: &dyn githunk_backend::AsyncActivityBackend,
    cache_dir: Option<&Path>,
    open_paths: &[PathBuf],
    recent_paths: &[PathBuf],
    scope_repo: Option<&PathBuf>,
    prefs: &githunk_activity::ActivityPreferences,
    cache: &ActivityHeaderCache,
    background_executor: Option<&gpui_kit::BackgroundExecutor>,
) -> (ActivitySummarySnapshot, ActivityHeaderCache, usize) {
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

    let mut next_repos: HashMap<PathBuf, RepoActivityDigest> = HashMap::new();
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

    let branch_scope = Some(prefs.branch_scope.clone());
    let use_mailmap = prefs.use_mailmap;
    let date_basis = prefs.date_basis;
    let author_alias_groups = prefs.author_alias_groups.clone();
    let (summary, next_cache) = if let Some(bg) = background_executor {
        bg.spawn(async move {
            let selected_digests: Vec<&RepoActivityDigest> = active_common_dirs
                .iter()
                .filter_map(|dir| next_repos.get(dir))
                .collect();
            let summary = merge_activity_digests(&selected_digests);
            let next_cache = ActivityHeaderCache {
                branch_scope,
                use_mailmap,
                date_basis,
                author_alias_groups,
                self_emails: sorted_self_emails,
                local_offset_secs,
                repos: next_repos,
            };
            (summary, next_cache)
        })
        .await
    } else {
        let selected_digests: Vec<&RepoActivityDigest> = active_common_dirs
            .iter()
            .filter_map(|dir| next_repos.get(dir))
            .collect();
        let summary = merge_activity_digests(&selected_digests);
        let next_cache = ActivityHeaderCache {
            branch_scope,
            use_mailmap,
            date_basis,
            author_alias_groups,
            self_emails: sorted_self_emails,
            local_offset_secs,
            repos: next_repos,
        };
        (summary, next_cache)
    };
    (summary, next_cache, rescanned_count)
}

/// Host [`ActivitySummaryService`] implementation registered in
/// [`githunk_plugin_api::ServiceRegistry`] under
/// [`githunk_plugin_api::ActivitySummaryServiceKey`].
pub(crate) struct AppShellActivitySummaryService {
    app: WeakEntity<AppShell>,
}

impl AppShellActivitySummaryService {
    pub(crate) fn new(app: WeakEntity<AppShell>) -> Self {
        Self { app }
    }
}

impl ActivitySummaryService for AppShellActivitySummaryService {
    fn request_summary(&self, scope: ActivitySummaryScope, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| app.request_activity_summary(scope, cx));
        });
    }
}

impl AppShell {
    /// Schedules an asynchronous background commit-activity summary scan for
    /// `scope` (debounced in production to coalesce bursts of repo events) and
    /// broadcasts [`WorkbenchEvent::ActivitySummaryUpdated`] when complete.
    pub fn request_activity_summary(
        &mut self,
        scope: ActivitySummaryScope,
        cx: &mut Context<Self>,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        let debounce = None;
        #[cfg(not(any(test, feature = "test-support")))]
        let debounce = Some(ACTIVITY_SUMMARY_REFRESH_DEBOUNCE);
        self.spawn_activity_summary_scan(scope, debounce, cx);
    }

    pub(crate) fn spawn_activity_summary_scan(
        &mut self,
        scope: ActivitySummaryScope,
        debounce: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        let Some(activity_backend) = self.services.activity.clone() else {
            self.activity_summary_scan_task = None;
            return;
        };
        let mut raw_open_paths: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
        for tab in self.repository_tabs() {
            let tab_ref = tab.read(cx);
            if !tab_ref.origin.is_local() {
                continue;
            }
            let extra_worktree =
                (!tab_ref.parent_stack.is_empty()).then(|| tab_ref.active_worktree.clone());
            raw_open_paths.push((tab_ref.root_repo_path.clone(), extra_worktree));
        }
        let recent_paths: Vec<PathBuf> = self
            .tab_state
            .workspaces
            .repositories()
            .iter()
            .filter(|entry| entry.origin.is_local())
            .map(|entry| entry.path.clone())
            .collect();
        if raw_open_paths.is_empty() && recent_paths.is_empty() {
            self.activity_summary_scan_task = None;
            return;
        }
        let scope_repo = match scope {
            ActivitySummaryScope::CurrentRepository => self.active_tab().and_then(|tab| {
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
            ActivitySummaryScope::AllRepositories => None,
        };
        let prefs = self
            .settings_form
            .settings
            .activity
            .to_activity_preferences();
        let cache_dir = self.activity_cache_dir.clone();
        let cache = self.activity_summary_cache.clone();
        let host = Arc::clone(&self.host);
        self.activity_summary_scan_gen = self.activity_summary_scan_gen.wrapping_add(1);
        let scan_gen = self.activity_summary_scan_gen;
        let app_weak = cx.weak_entity();
        self.activity_summary_scan_task = Some(cx.spawn(async move |_, cx| {
            let bg = cx.background_executor().clone();
            if let Some(delay) = debounce {
                bg.timer(delay).await;
            }
            let open_paths = bg
                .spawn(async move {
                    let mut paths = Vec::with_capacity(raw_open_paths.len());
                    for (root, extra_worktree) in raw_open_paths {
                        paths.push(host.normalize_path(&root));
                        if let Some(worktree) = extra_worktree {
                            paths.push(worktree);
                        }
                    }
                    paths
                })
                .await;
            let (summary, next_cache, _rescanned) = scan_activity_summary_with_cache_impl(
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
                    app.activity_summary_cache = next_cache;
                    if app.activity_summary_scan_gen == scan_gen {
                        app.update_activity_summary(summary, cx);
                    }
                })
                .ok();
        }));
    }
}
