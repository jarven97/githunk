use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use githunk_backend::{
    ActivityBranchScope, ActivityRepoStatus, AsyncActivityBackend, IncrementalHeaderScanOutcome,
    RepoActivityHeaderScan,
};
use githunk_plugin_api::{ActivityDaySummary, ActivitySummarySnapshot};

use crate::model::AuthorIdentityResolver;
use crate::preferences::{ActivityDateBasis, ActivityPreferences, AuthorAliasGroupConfig};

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
        let cached_digest = reusable_repos.and_then(|map| {
            map.get(&context.common_dir).or_else(|| {
                map.iter()
                    .find(|(k, _)| {
                        githunk_util::path::paths_equivalent_lexical(k, &context.common_dir)
                    })
                    .map(|(_, v)| v)
            })
        });
        if let Some(target) = scope_repo
            && !githunk_util::path::paths_equivalent_lexical(&context.common_dir, target)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_commit(
        oid_byte: u8,
        author_ix: u32,
        ts: i64,
        is_merge: bool,
    ) -> githunk_backend::ActivityCommitRecord {
        let mut oid = [0u8; 20];
        oid[0] = oid_byte;
        githunk_backend::ActivityCommitRecord {
            oid,
            author_ix,
            authored_ts: ts,
            committed_ts: ts,
            is_merge,
        }
    }

    #[test]
    fn activity_digest_matches_build_activity_summary() {
        let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());
        let ts_for = |date: NaiveDate, h: u32, m: u32| -> i64 {
            date.and_hms_opt(h, m, 0)
                .unwrap()
                .and_utc()
                .timestamp()
                .saturating_sub(local_offset_secs)
        };

        let day_a = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let day_b = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let day_c = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();

        let scan_a = RepoActivityHeaderScan {
            common_dir: PathBuf::from("/tmp/repo-a/.git"),
            refs_fingerprint: 111,
            tip_oids: Vec::new(),
            authors: vec![
                githunk_backend::RawActivityAuthor {
                    name: "Me".into(),
                    email: "me@example.com".into(),
                },
                githunk_backend::RawActivityAuthor {
                    name: "Other".into(),
                    email: "other@example.com".into(),
                },
            ],
            commits: vec![
                make_commit(1, 0, ts_for(day_a, 7, 15), false),
                make_commit(2, 0, ts_for(day_a, 23, 30), false),
                make_commit(3, 0, ts_for(day_a, 12, 0), true),
                make_commit(4, 1, ts_for(day_b, 10, 0), false),
                make_commit(5, 0, ts_for(day_c, 14, 0), false),
            ],
        };

        let scan_b = RepoActivityHeaderScan {
            common_dir: PathBuf::from("/tmp/repo-b/.git"),
            refs_fingerprint: 222,
            tip_oids: Vec::new(),
            authors: vec![githunk_backend::RawActivityAuthor {
                name: "Me".into(),
                email: "me@example.com".into(),
            }],
            commits: vec![
                make_commit(6, 0, ts_for(day_b, 8, 30), false),
                make_commit(7, 0, ts_for(day_b, 2, 59), false),
            ],
        };

        let self_emails = HashSet::from(["me@example.com".to_string()]);
        let resolver = AuthorIdentityResolver::new(&[], &self_emails);
        let empty_stats = HashMap::new();
        let inputs = vec![
            crate::model::RepoActivityInput {
                common_dir: scan_a.common_dir.as_path(),
                work_dir: Path::new("/tmp/repo-a"),
                display_name: "repo-a",
                scan: &scan_a,
                line_stats: &empty_stats,
            },
            crate::model::RepoActivityInput {
                common_dir: scan_b.common_dir.as_path(),
                work_dir: Path::new("/tmp/repo-b"),
                display_name: "repo-b",
                scan: &scan_b,
                line_stats: &empty_stats,
            },
        ];

        let expected = crate::build_activity_summary_snapshot(
            &inputs,
            &resolver,
            ActivityDateBasis::AuthorDate,
            None,
        );

        let digest_a = digest_repo_activity_scan(
            &scan_a,
            &resolver,
            ActivityDateBasis::AuthorDate,
            local_offset_secs,
        );
        let digest_b = digest_repo_activity_scan(
            &scan_b,
            &resolver,
            ActivityDateBasis::AuthorDate,
            local_offset_secs,
        );
        let actual = merge_activity_digests(&[&digest_a, &digest_b]);

        assert_eq!(actual, expected);
        assert_eq!(actual.early_bird_commits, 2);
        assert_eq!(actual.night_owl_commits, 2);
        assert_eq!(actual.max_weekly_repos, 2);
    }

    #[test]
    fn background_pet_activity_scan_matches_inline_digest() {
        use gpui_kit::TestAppContext;

        struct StubActivityBackend {
            context: githunk_core::RepoContext,
            scan: RepoActivityHeaderScan,
        }

        impl AsyncActivityBackend for StubActivityBackend {
            fn resolve_repositories(
                &self,
                _roots: Vec<PathBuf>,
            ) -> githunk_backend::BoxFuture<'_, Vec<githunk_backend::ActivityRepoEntry>>
            {
                let context = self.context.clone();
                Box::pin(async move {
                    vec![githunk_backend::ActivityRepoEntry {
                        input_path: context.work_dir.clone(),
                        status: ActivityRepoStatus::Ready {
                            context,
                            display_name: "stub".to_owned(),
                            local_branches: Vec::new(),
                        },
                    }]
                })
            }

            fn read_configured_user_emails(
                &self,
                _repo_roots: Vec<PathBuf>,
            ) -> githunk_backend::BoxFuture<'_, HashSet<String>> {
                Box::pin(async { HashSet::from(["me@example.com".to_owned()]) })
            }

            fn scan_headers_incremental(
                &self,
                _context: githunk_core::RepoContext,
                _scope: ActivityBranchScope,
                _use_mailmap: bool,
                cached_fingerprint: Option<u64>,
            ) -> githunk_backend::BoxFuture<
                '_,
                Result<IncrementalHeaderScanOutcome, githunk_backend::BackendError>,
            > {
                let scan = self.scan.clone();
                Box::pin(async move {
                    if cached_fingerprint == Some(scan.refs_fingerprint) {
                        Ok(IncrementalHeaderScanOutcome::Unchanged)
                    } else {
                        Ok(IncrementalHeaderScanOutcome::Updated(scan))
                    }
                })
            }

            fn scan_line_stats_for_oids(
                &self,
                _context: githunk_core::RepoContext,
                _oids: Vec<[u8; 20]>,
            ) -> githunk_backend::BoxFuture<
                '_,
                Result<
                    HashMap<[u8; 20], githunk_backend::CommitLineStats>,
                    githunk_backend::BackendError,
                >,
            > {
                Box::pin(async { Ok(HashMap::new()) })
            }

            fn scan_line_stats_since(
                &self,
                _context: githunk_core::RepoContext,
                _scope: ActivityBranchScope,
                _since_ts: Option<i64>,
            ) -> githunk_backend::BoxFuture<
                '_,
                Result<
                    HashMap<[u8; 20], githunk_backend::CommitLineStats>,
                    githunk_backend::BackendError,
                >,
            > {
                Box::pin(async { Ok(HashMap::new()) })
            }

            fn load_commits_summary(
                &self,
                _context: githunk_core::RepoContext,
                _oids: Vec<[u8; 20]>,
                _use_mailmap: bool,
            ) -> githunk_backend::BoxFuture<
                '_,
                Result<Vec<githunk_backend::ActivityCommitDetail>, githunk_backend::BackendError>,
            > {
                Box::pin(async { Ok(Vec::new()) })
            }
        }

        let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());
        let day = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let ts = day
            .and_hms_opt(7, 30, 0)
            .unwrap()
            .and_utc()
            .timestamp()
            .saturating_sub(local_offset_secs);
        let common_dir = PathBuf::from("/tmp/stub-bg-pet/.git");
        let work_dir = PathBuf::from("/tmp/stub-bg-pet");
        let backend = StubActivityBackend {
            context: githunk_core::RepoContext {
                work_dir: work_dir.clone(),
                git_dir: common_dir.clone(),
                common_dir: common_dir.clone(),
                parent_stack: Vec::new(),
            },
            scan: RepoActivityHeaderScan {
                common_dir: common_dir.clone(),
                refs_fingerprint: 777,
                tip_oids: Vec::new(),
                authors: vec![githunk_backend::RawActivityAuthor {
                    name: "Me".into(),
                    email: "me@example.com".into(),
                }],
                commits: vec![make_commit(1, 0, ts, false)],
            },
        };
        let prefs = ActivityPreferences::default();
        let empty_cache = ActivityHeaderCache::default();

        let (inline_summary, inline_cache, inline_rescanned) =
            futures::executor::block_on(scan_activity_summary_with_cache_async(
                &backend,
                None,
                std::slice::from_ref(&work_dir),
                &[],
                None,
                &prefs,
                &empty_cache,
            ));

        let cx = TestAppContext::single();
        let bg = cx.background_executor.clone();
        let out = std::rc::Rc::new(std::cell::RefCell::new(None));
        let out_slot = std::rc::Rc::clone(&out);
        let task = cx.spawn(async move |_| {
            let res = scan_activity_summary_with_cache_impl(
                &backend,
                None,
                std::slice::from_ref(&work_dir),
                &[],
                None,
                &prefs,
                &empty_cache,
                Some(&bg),
            )
            .await;
            *out_slot.borrow_mut() = Some(res);
        });
        cx.run_until_parked();
        drop(task);
        let (bg_summary, bg_cache, bg_rescanned) = out
            .borrow_mut()
            .take()
            .expect("background pet activity scan should complete");

        assert_eq!(bg_summary, inline_summary);
        assert_eq!(bg_cache.repos, inline_cache.repos);
        assert_eq!(bg_rescanned, 1);
        assert_eq!(inline_rescanned, 1);
    }
}
