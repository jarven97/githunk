use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDate, TimeZone};
use githunk_backend::ActivityBackend;
use githunk_git_types::{
    ActivityBranchScope, ActivityCommitDetail, ActivityCommitRecord, ActivityRepoEntry,
    ActivityRepoStatus, CommitLineStats, IncrementalHeaderScanOutcome, RepoActivityHeaderScan,
    RepoContext,
};
use githunk_plugin_review_api::ReviewLedgerStore;
use githunk_plugin_review_api::{ReviewQuery, ReviewRecord};

#[cfg(not(target_family = "wasm"))]
use crate::cache::{
    load_headers_cache, load_line_stats_cache, save_headers_cache, save_line_stats_cache,
};
use crate::model::DayCommitRef;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScanPhase {
    #[default]
    Idle,
    ScanningHeaders,
    ScanningLineStats,
    Ready,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanProgress {
    pub phase: ScanPhase,
    pub total_repos: usize,
    pub headers_done: usize,
    pub stats_done: usize,
}

#[derive(Clone, Debug)]
pub struct RepoHeaderTaskOutcome {
    pub common_dir: PathBuf,
    pub result: Result<Option<RepoActivityHeaderScan>, String>,
}

#[derive(Clone, Debug)]
pub struct RepoLineStatsTaskOutcome {
    pub common_dir: PathBuf,
    pub stats: HashMap<[u8; 20], CommitLineStats>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ResolvedRepositoriesBatch {
    pub entries: Vec<ActivityRepoEntry>,
    pub open_common_dirs: HashSet<PathBuf>,
    pub self_emails: HashSet<String>,
}

pub fn scan_concurrency() -> usize {
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4)
        .min(4)
}

pub fn resolve_repos_and_self_emails(
    backend: &dyn ActivityBackend,
    open_paths: &[PathBuf],
    recent_paths: &[PathBuf],
) -> ResolvedRepositoriesBatch {
    let mut combined = Vec::with_capacity(open_paths.len() + recent_paths.len());
    combined.extend(open_paths.iter().cloned());
    combined.extend(recent_paths.iter().cloned());

    let canonicalize = |path: &PathBuf| -> PathBuf {
        #[cfg(not(target_family = "wasm"))]
        {
            std::fs::canonicalize(path).unwrap_or_else(|_| path.clone())
        }
        #[cfg(target_family = "wasm")]
        {
            path.clone()
        }
    };

    let open_set: HashSet<PathBuf> = open_paths.iter().map(canonicalize).collect();

    let entries = backend.resolve_repositories(&combined);
    let mut work_dirs = Vec::new();
    let mut open_common_dirs = HashSet::new();
    for entry in &entries {
        if let ActivityRepoStatus::Ready { context, .. } = &entry.status {
            work_dirs.push(context.work_dir.clone());
            let canonical_input = canonicalize(&entry.input_path);
            let canonical_work = canonicalize(&context.work_dir);
            if open_set.contains(&canonical_input)
                || open_set.contains(&canonical_work)
                || open_set.contains(&entry.input_path)
            {
                open_common_dirs.insert(context.common_dir.clone());
            }
        }
    }

    let self_emails = backend.read_configured_user_emails(&work_dirs);
    ResolvedRepositoriesBatch {
        entries,
        open_common_dirs,
        self_emails,
    }
}

pub fn scan_repo_headers_or_cached(
    backend: &dyn ActivityBackend,
    cache_dir: Option<&Path>,
    context: &RepoContext,
    scope: &ActivityBranchScope,
    use_mailmap: bool,
    cached_scan: Option<&RepoActivityHeaderScan>,
) -> RepoHeaderTaskOutcome {
    #[cfg(not(target_family = "wasm"))]
    let disk_scan = if cached_scan.is_none() {
        cache_dir.and_then(|dir| load_headers_cache(dir, &context.common_dir, scope, use_mailmap))
    } else {
        None
    };
    #[cfg(target_family = "wasm")]
    let disk_scan: Option<RepoActivityHeaderScan> = {
        let _ = cache_dir;
        None
    };
    let loaded_from_disk = disk_scan.is_some();
    let base_scan = cached_scan.or(disk_scan.as_ref());

    let result = match backend.scan_headers_incremental(context, scope, use_mailmap, base_scan) {
        Ok(IncrementalHeaderScanOutcome::Unchanged) => {
            if loaded_from_disk {
                Ok(disk_scan)
            } else {
                Ok(None)
            }
        }
        Ok(IncrementalHeaderScanOutcome::Updated(fresh_scan)) => {
            #[cfg(not(target_family = "wasm"))]
            if let Some(dir) = cache_dir
                && let Err(error) = save_headers_cache(dir, scope, use_mailmap, &fresh_scan)
            {
                log::warn!(
                    "Failed to save activity headers cache for {}: {error}",
                    context.common_dir.display()
                );
            }
            Ok(Some(fresh_scan))
        }
        Err(error) => Err(error.to_string()),
    };

    RepoHeaderTaskOutcome {
        common_dir: context.common_dir.clone(),
        result,
    }
}

pub fn collect_missing_line_stat_oids(
    commits: &[ActivityCommitRecord],
    known: &HashMap<[u8; 20], CommitLineStats>,
    window_start_ts: Option<i64>,
) -> Vec<[u8; 20]> {
    let mut missing = Vec::new();
    for commit in commits {
        if commit.is_merge {
            continue;
        }
        let in_window = window_start_ts
            .is_none_or(|min_ts| commit.authored_ts >= min_ts || commit.committed_ts >= min_ts);
        if in_window && !known.contains_key(&commit.oid) {
            missing.push(commit.oid);
        }
    }
    missing
}

pub fn load_or_scan_repo_line_stats(
    backend: &dyn ActivityBackend,
    cache_dir: &Path,
    context: &RepoContext,
    commits: &[ActivityCommitRecord],
    precomputed_missing_oids: Option<Vec<[u8; 20]>>,
    window_start_ts: Option<i64>,
    scope: &ActivityBranchScope,
) -> RepoLineStatsTaskOutcome {
    if let Some(missing_oids) = precomputed_missing_oids {
        if missing_oids.is_empty() {
            return RepoLineStatsTaskOutcome {
                common_dir: context.common_dir.clone(),
                stats: HashMap::new(),
                error: None,
            };
        }
        let fetched = if missing_oids.len() > 2000 && window_start_ts.is_some() {
            let safe_since = window_start_ts.map(|ts| ts.saturating_sub(86_400));
            backend.scan_line_stats_since(context, scope, safe_since)
        } else {
            backend.scan_line_stats_for_oids(context, &missing_oids)
        };
        let mut delta = HashMap::new();
        let mut scan_error = None;
        match fetched {
            Ok(new_stats) => {
                delta.extend(new_stats);
                for oid in &missing_oids {
                    delta.entry(*oid).or_default();
                }
                #[cfg(not(target_family = "wasm"))]
                {
                    let mut disk_map = load_line_stats_cache(cache_dir, &context.common_dir);
                    disk_map.extend(delta.iter().map(|(&k, &v)| (k, v)));
                    if let Err(error) =
                        save_line_stats_cache(cache_dir, &context.common_dir, &disk_map)
                    {
                        log::warn!(
                            "Failed to save activity cache for {}: {error}",
                            context.common_dir.display()
                        );
                    }
                }
                #[cfg(target_family = "wasm")]
                let _ = cache_dir;
            }
            Err(error) => {
                scan_error = Some(error.to_string());
            }
        }
        return RepoLineStatsTaskOutcome {
            common_dir: context.common_dir.clone(),
            stats: delta,
            error: scan_error,
        };
    }

    #[cfg(not(target_family = "wasm"))]
    let mut stats_map = load_line_stats_cache(cache_dir, &context.common_dir);
    #[cfg(target_family = "wasm")]
    let mut stats_map: HashMap<[u8; 20], CommitLineStats> = {
        let _ = cache_dir;
        HashMap::new()
    };
    let mut dirty = false;
    let mut missing_oids = Vec::new();
    for commit in commits {
        if commit.is_merge {
            if let std::collections::hash_map::Entry::Vacant(slot) = stats_map.entry(commit.oid) {
                slot.insert(CommitLineStats::default());
                dirty = true;
            }
            continue;
        }
        let in_window = window_start_ts
            .is_none_or(|min_ts| commit.authored_ts >= min_ts || commit.committed_ts >= min_ts);
        if in_window && !stats_map.contains_key(&commit.oid) {
            missing_oids.push(commit.oid);
        }
    }

    let mut scan_error = None;
    if !missing_oids.is_empty() {
        let fetched = if missing_oids.len() > 2000 && window_start_ts.is_some() {
            let safe_since = window_start_ts.map(|ts| ts.saturating_sub(86_400));
            backend.scan_line_stats_since(context, scope, safe_since)
        } else {
            backend.scan_line_stats_for_oids(context, &missing_oids)
        };
        match fetched {
            Ok(new_stats) => {
                for (oid, value) in new_stats {
                    stats_map.insert(oid, value);
                    dirty = true;
                }
                for oid in &missing_oids {
                    if !stats_map.contains_key(oid) {
                        stats_map.insert(*oid, CommitLineStats::default());
                        dirty = true;
                    }
                }
            }
            Err(error) => {
                scan_error = Some(error.to_string());
            }
        }
    }

    #[cfg(not(target_family = "wasm"))]
    if dirty && let Err(error) = save_line_stats_cache(cache_dir, &context.common_dir, &stats_map) {
        log::warn!(
            "Failed to save activity cache for {}: {error}",
            context.common_dir.display()
        );
    }
    #[cfg(target_family = "wasm")]
    let _ = dirty;

    // Only keep commits inside the active time window in RAM; historical stats
    // stay on disk in the binary cache and are reloaded on demand if the user
    // widens the range.
    if let Some(min_ts) = window_start_ts {
        let in_window_oids: HashSet<[u8; 20]> = commits
            .iter()
            .filter(|c| c.authored_ts >= min_ts || c.committed_ts >= min_ts)
            .map(|c| c.oid)
            .collect();
        stats_map.retain(|oid, _| in_window_oids.contains(oid));
        stats_map.shrink_to_fit();
    }

    RepoLineStatsTaskOutcome {
        common_dir: context.common_dir.clone(),
        stats: stats_map,
        error: scan_error,
    }
}

#[derive(Clone, Debug)]
pub struct LoadedDayCommitDetail {
    pub repo_common_dir: PathBuf,
    pub repo_work_dir: PathBuf,
    pub repo_name: String,
    pub detail: ActivityCommitDetail,
    pub insertions: u32,
    pub deletions: u32,
}

pub fn load_day_commit_details(
    backend: &dyn ActivityBackend,
    contexts: &HashMap<PathBuf, RepoContext>,
    refs: &[DayCommitRef],
    use_mailmap: bool,
) -> Vec<LoadedDayCommitDetail> {
    let mut by_repo: HashMap<PathBuf, Vec<&DayCommitRef>> = HashMap::new();
    for item in refs {
        by_repo
            .entry(item.repo_common_dir.to_path_buf())
            .or_default()
            .push(item);
    }

    let mut details_map: HashMap<(PathBuf, [u8; 20]), ActivityCommitDetail> = HashMap::new();
    for (common_dir, repo_refs) in by_repo {
        let Some(context) = contexts.get(&common_dir) else {
            continue;
        };
        let oids = repo_refs.iter().map(|item| item.oid).collect::<Vec<_>>();
        match backend.load_commits_summary(context, &oids, use_mailmap) {
            Ok(loaded) => {
                for detail in loaded {
                    details_map.insert((common_dir.clone(), detail.oid), detail);
                }
            }
            Err(error) => {
                log::warn!(
                    "Failed to load activity commit details for {}: {error}",
                    common_dir.display()
                );
            }
        }
    }

    refs.iter()
        .filter_map(|item| {
            let common_dir = item.repo_common_dir.to_path_buf();
            let detail = details_map.remove(&(common_dir.clone(), item.oid))?;
            Some(LoadedDayCommitDetail {
                repo_common_dir: common_dir,
                repo_work_dir: item.repo_work_dir.to_path_buf(),
                repo_name: item.repo_name.to_string(),
                detail,
                insertions: item.insertions,
                deletions: item.deletions,
            })
        })
        .collect()
}

pub fn load_reviews_in_range(
    store: &dyn ReviewLedgerStore,
    start_date: NaiveDate,
    end_date: NaiveDate,
) -> Vec<ReviewRecord> {
    let (start, end) = if start_date <= end_date {
        (start_date, end_date)
    } else {
        (end_date, start_date)
    };
    let since_ts = Local
        .from_local_datetime(&start.and_hms_opt(0, 0, 0).expect("valid midnight"))
        .earliest()
        .map(|dt| dt.timestamp());
    let until_ts = Local
        .from_local_datetime(&end.and_hms_opt(23, 59, 59).expect("valid end of day"))
        .latest()
        .map(|dt| dt.timestamp());

    match store.query_records(&ReviewQuery {
        since_ts,
        until_ts,
        repo_ids: None,
    }) {
        Ok(records) => records,
        Err(error) => {
            log::warn!("Failed to load review records: {error}");
            Vec::new()
        }
    }
}

pub async fn resolve_repos_and_self_emails_async(
    backend: &dyn crate::types::AsyncActivityBackend,
    open_paths: &[PathBuf],
    recent_paths: &[PathBuf],
) -> ResolvedRepositoriesBatch {
    let mut ordered_roots = Vec::with_capacity(open_paths.len() + recent_paths.len());
    let mut seen_input = HashSet::new();
    let open_set: HashSet<&PathBuf> = open_paths.iter().collect();

    for path in open_paths.iter().chain(recent_paths.iter()) {
        if seen_input.insert(path.clone()) {
            ordered_roots.push(path.clone());
        }
    }

    let entries = backend.resolve_repositories(ordered_roots.clone()).await;
    let mut open_common_dirs = HashSet::new();
    let mut ready_work_dirs = Vec::new();
    for entry in &entries {
        if let ActivityRepoStatus::Ready { context, .. } = &entry.status {
            if open_set.contains(&entry.input_path) {
                open_common_dirs.insert(context.common_dir.clone());
            }
            ready_work_dirs.push(context.work_dir.clone());
        }
    }
    let self_emails = backend.read_configured_user_emails(ready_work_dirs).await;
    ResolvedRepositoriesBatch {
        entries,
        open_common_dirs,
        self_emails,
    }
}

pub async fn scan_repo_headers_async(
    backend: &dyn crate::types::AsyncActivityBackend,
    context: &RepoContext,
    scope: &ActivityBranchScope,
    use_mailmap: bool,
    cached_fingerprint: Option<u64>,
) -> RepoHeaderTaskOutcome {
    let result = match backend
        .scan_headers_incremental(
            context.clone(),
            scope.clone(),
            use_mailmap,
            cached_fingerprint,
        )
        .await
    {
        Ok(IncrementalHeaderScanOutcome::Unchanged) => Ok(None),
        Ok(IncrementalHeaderScanOutcome::Updated(scan)) => Ok(Some(scan)),
        Err(error) => Err(error.to_string()),
    };
    RepoHeaderTaskOutcome {
        common_dir: context.common_dir.clone(),
        result,
    }
}

pub async fn scan_repo_headers_or_cached_async(
    backend: &dyn crate::types::AsyncActivityBackend,
    cache_dir: Option<&Path>,
    context: &RepoContext,
    scope: &ActivityBranchScope,
    use_mailmap: bool,
    cached_fingerprint: Option<u64>,
) -> RepoHeaderTaskOutcome {
    #[cfg(not(target_family = "wasm"))]
    let disk_scan = if cached_fingerprint.is_none() {
        cache_dir.and_then(|dir| load_headers_cache(dir, &context.common_dir, scope, use_mailmap))
    } else {
        None
    };
    #[cfg(target_family = "wasm")]
    let disk_scan: Option<RepoActivityHeaderScan> = {
        let _ = cache_dir;
        None
    };
    let loaded_from_disk = disk_scan.is_some();
    let effective_fp =
        cached_fingerprint.or_else(|| disk_scan.as_ref().map(|s| s.refs_fingerprint));

    let result = match backend
        .scan_headers_incremental(context.clone(), scope.clone(), use_mailmap, effective_fp)
        .await
    {
        Ok(IncrementalHeaderScanOutcome::Unchanged) => {
            if loaded_from_disk {
                Ok(disk_scan)
            } else {
                Ok(None)
            }
        }
        Ok(IncrementalHeaderScanOutcome::Updated(fresh_scan)) => {
            #[cfg(not(target_family = "wasm"))]
            if let Some(dir) = cache_dir
                && let Err(error) = save_headers_cache(dir, scope, use_mailmap, &fresh_scan)
            {
                log::warn!(
                    "Failed to save activity headers cache for {}: {error}",
                    context.common_dir.display()
                );
            }
            Ok(Some(fresh_scan))
        }
        Err(error) => Err(error.to_string()),
    };

    RepoHeaderTaskOutcome {
        common_dir: context.common_dir.clone(),
        result,
    }
}

pub async fn load_reviews_in_range_async(
    store: &dyn githunk_plugin_review_api::AsyncReviewStore,
    start_date: NaiveDate,
    end_date: NaiveDate,
) -> Vec<ReviewRecord> {
    let (start, end) = if start_date <= end_date {
        (start_date, end_date)
    } else {
        (end_date, start_date)
    };
    let since_ts = Local
        .from_local_datetime(&start.and_hms_opt(0, 0, 0).expect("valid midnight"))
        .earliest()
        .map(|dt| dt.timestamp());
    let until_ts = Local
        .from_local_datetime(&end.and_hms_opt(23, 59, 59).expect("valid end of day"))
        .latest()
        .map(|dt| dt.timestamp());

    match store
        .query_records(ReviewQuery {
            since_ts,
            until_ts,
            repo_ids: None,
        })
        .await
    {
        Ok(records) => records,
        Err(error) => {
            log::warn!("Failed to load async review records: {error}");
            Vec::new()
        }
    }
}

pub async fn load_or_scan_repo_line_stats_async(
    backend: &dyn crate::types::AsyncActivityBackend,
    context: &RepoContext,
    commits: &[ActivityCommitRecord],
    precomputed_missing: Option<Vec<[u8; 20]>>,
    window_start_ts: Option<i64>,
    scope: &ActivityBranchScope,
) -> RepoLineStatsTaskOutcome {
    let missing_oids: Vec<[u8; 20]> = match precomputed_missing {
        Some(oids) => oids,
        None => commits
            .iter()
            .filter(|c| window_start_ts.is_none_or(|since| c.authored_ts >= since))
            .map(|c| c.oid)
            .collect(),
    };
    if missing_oids.is_empty() {
        return RepoLineStatsTaskOutcome {
            common_dir: context.common_dir.clone(),
            stats: HashMap::new(),
            error: None,
        };
    }

    let result = if missing_oids.len() >= 128 && window_start_ts.is_some() {
        let safe_since = window_start_ts.map(|ts| ts.saturating_sub(86_400));
        backend
            .scan_line_stats_since(context.clone(), scope.clone(), safe_since)
            .await
    } else {
        backend
            .scan_line_stats_for_oids(context.clone(), missing_oids.clone())
            .await
    };

    match result {
        Ok(mut stats) => {
            for oid in &missing_oids {
                stats.entry(*oid).or_default();
            }
            RepoLineStatsTaskOutcome {
                common_dir: context.common_dir.clone(),
                stats,
                error: None,
            }
        }
        Err(error) => RepoLineStatsTaskOutcome {
            common_dir: context.common_dir.clone(),
            stats: HashMap::new(),
            error: Some(error.to_string()),
        },
    }
}

pub async fn load_day_commit_details_async(
    backend: &dyn crate::types::AsyncActivityBackend,
    contexts: &HashMap<PathBuf, RepoContext>,
    refs: &[DayCommitRef],
    use_mailmap: bool,
) -> Vec<LoadedDayCommitDetail> {
    let mut by_repo: HashMap<PathBuf, Vec<&DayCommitRef>> = HashMap::new();
    for item in refs {
        by_repo
            .entry(item.repo_common_dir.to_path_buf())
            .or_default()
            .push(item);
    }

    let mut details_map: HashMap<(PathBuf, [u8; 20]), ActivityCommitDetail> = HashMap::new();
    for (common_dir, repo_refs) in by_repo {
        let Some(context) = contexts.get(&common_dir) else {
            continue;
        };
        let oids = repo_refs.iter().map(|item| item.oid).collect::<Vec<_>>();
        match backend
            .load_commits_summary(context.clone(), oids, use_mailmap)
            .await
        {
            Ok(loaded) => {
                for detail in loaded {
                    details_map.insert((common_dir.clone(), detail.oid), detail);
                }
            }
            Err(error) => {
                log::warn!(
                    "Failed to load async commit details for {}: {error}",
                    common_dir.display()
                );
            }
        }
    }

    refs.iter()
        .filter_map(|item| {
            let common_dir = item.repo_common_dir.to_path_buf();
            let detail = details_map.remove(&(common_dir.clone(), item.oid))?;
            Some(LoadedDayCommitDetail {
                repo_common_dir: common_dir,
                repo_work_dir: item.repo_work_dir.to_path_buf(),
                repo_name: item.repo_name.to_string(),
                detail,
                insertions: item.insertions,
                deletions: item.deletions,
            })
        })
        .collect()
}
