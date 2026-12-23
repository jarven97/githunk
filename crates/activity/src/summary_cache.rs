use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use githunk_backend::AsyncActivityBackend;
use githunk_core::{
    ActivityBranchScope, ActivityDateBasis, ActivityPreferences, ActivityRepoStatus,
    AuthorAliasGroupConfig, IncrementalHeaderScanOutcome, RepoActivityHeaderScan,
};
use githunk_plugin_api::{ActivityDaySummary, ActivitySummarySnapshot};

use crate::model::AuthorIdentityResolver;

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
    pub branch_scope: Option<ActivityBranchScope>,
    pub use_mailmap: bool,
    pub date_basis: ActivityDateBasis,
    pub author_alias_groups: Vec<AuthorAliasGroupConfig>,
    pub self_emails: Vec<String>,
    pub local_offset_secs: i64,
    pub repos: HashMap<PathBuf, RepoActivityDigest>,
}

pub fn digest_repo_activity_scan(
    scan: &RepoActivityHeaderScan,
    resolver: &AuthorIdentityResolver,
    date_basis: ActivityDateBasis,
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
            ActivityDateBasis::AuthorDate => commit.authored_ts,
            ActivityDateBasis::CommitterDate => commit.committed_ts,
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

pub fn merge_activity_digests(digests: &[&RepoActivityDigest]) -> ActivitySummarySnapshot {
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
    backend: &dyn AsyncActivityBackend,
    cache_dir: Option<&Path>,
    open_paths: &[PathBuf],
    recent_paths: &[PathBuf],
    scope_repo: Option<&PathBuf>,
    prefs: &ActivityPreferences,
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
pub async fn scan_activity_summary_with_cache_impl(
    backend: &dyn AsyncActivityBackend,
    cache_dir: Option<&Path>,
    open_paths: &[PathBuf],
    recent_paths: &[PathBuf],
    scope_repo: Option<&PathBuf>,
    prefs: &ActivityPreferences,
    cache: &ActivityHeaderCache,
    background_executor: Option<&gpui_kit::BackgroundExecutor>,
) -> (ActivitySummarySnapshot, ActivityHeaderCache, usize) {
    let batch =
        crate::scanner::resolve_repos_and_self_emails_async(backend, open_paths, recent_paths)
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

    let resolver = Arc::new(AuthorIdentityResolver::new(
        &prefs.author_alias_groups,
        &batch.self_emails,
    ));

    let mut next_repos: HashMap<PathBuf, RepoActivityDigest> = HashMap::new();
    let mut active_common_dirs: Vec<PathBuf> = Vec::new();
    let mut rescanned_count = 0usize;

    for entry in batch.entries {
        let ActivityRepoStatus::Ready { context, .. } = entry.status else {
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
                        crate::cache::load_headers_cache(&dir, &common_dir, &scope, use_mailmap)
                    })
                    .await
                } else {
                    crate::cache::load_headers_cache(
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
        let disk_scan: Option<RepoActivityHeaderScan> = {
            let _ = cache_dir;
            None
        };
        let effective_fp = cached_fp.or_else(|| disk_scan.as_ref().map(|s| s.refs_fingerprint));

        let scan_to_digest: Option<(RepoActivityHeaderScan, bool)> = match backend
            .scan_headers_incremental(
                context.clone(),
                prefs.branch_scope.clone(),
                prefs.use_mailmap,
                effective_fp,
            )
            .await
        {
            Ok(IncrementalHeaderScanOutcome::Unchanged) => disk_scan.map(|scan| (scan, false)),
            Ok(IncrementalHeaderScanOutcome::Updated(fresh_scan)) => Some((fresh_scan, true)),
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
                        && let Err(error) =
                            crate::cache::save_headers_cache(&dir, &scope, use_mailmap, &scan)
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
                    && let Err(error) = crate::cache::save_headers_cache(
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
