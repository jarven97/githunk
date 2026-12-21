use crate::model::{
    ActivityDimension, ActivityFilter, AuthorIdentityResolver, MonthlyReportFilter,
    RepoActivityInput, aggregate_activity, build_activity_summary_snapshot, build_monthly_report,
    collect_day_commits,
};
use crate::scanner::{
    ScanPhase, ScanProgress, collect_missing_line_stat_oids, load_day_commit_details,
    load_day_commit_details_async, load_or_scan_repo_line_stats,
    load_or_scan_repo_line_stats_async, load_reviews_in_range, load_reviews_in_range_async,
    resolve_repos_and_self_emails, resolve_repos_and_self_emails_async, scan_concurrency,
    scan_repo_headers_or_cached, scan_repo_headers_or_cached_async,
};
use chrono::{Local, NaiveDate, TimeZone};
use futures::stream::{self, StreamExt};
use githunk_core::{ActivityRepoStatus, RepoActivityHeaderScan, RepoContext};
use gpui_kit::Context;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use web_time::{Duration, Instant};

use super::*;

impl ActivityView {
    pub(super) fn apply_pending_targets(&mut self) {
        if let Some(target_path) = &self.pending_target_repo {
            #[cfg(not(target_family = "wasm"))]
            let target_canon =
                std::fs::canonicalize(target_path).unwrap_or_else(|_| target_path.clone());
            #[cfg(target_family = "wasm")]
            let target_canon = target_path.clone();
            for entry in &self.repos {
                if let ActivityRepoStatus::Ready { context, .. } = &entry.status
                    && (context.common_dir == *target_path
                        || context.work_dir == *target_path
                        || context.common_dir == target_canon
                        || context.work_dir == target_canon)
                {
                    self.selected_repos =
                        Some(std::iter::once(context.common_dir.clone()).collect());
                    self.pending_target_repo = None;
                    break;
                }
            }
        }

        if let Some((email, name)) = self.pending_target_author.take() {
            let resolver = self.identity_resolver();
            let resolved = resolver.resolve(&name, &email);
            self.selected_authors.clear();
            self.selected_authors.insert(resolved.canonical_id);
        }
    }

    pub(super) fn identity_resolver(&self) -> AuthorIdentityResolver {
        AuthorIdentityResolver::new(&self.prefs.author_alias_groups, &self.self_emails)
    }

    pub(super) fn ready_repos(&self) -> Vec<(RepoContext, String)> {
        self.repos
            .iter()
            .filter_map(|entry| match &entry.status {
                ActivityRepoStatus::Ready {
                    context,
                    display_name,
                    ..
                } => Some((context.clone(), display_name.clone())),
                _ => None,
            })
            .collect()
    }

    pub(super) fn active_window_since_ts(&self) -> Option<i64> {
        let today = Local::now().date_naive();
        let (start, _) = self.time_range.resolve_bounds(today);
        let buffered = start.pred_opt().unwrap_or(start);
        Local
            .from_local_datetime(&buffered.and_hms_opt(0, 0, 0).expect("valid midnight"))
            .earliest()
            .map(|dt| dt.timestamp())
    }

    pub(super) fn start_scan(&mut self, cx: &mut Context<Self>) {
        self.scan_generation += 1;
        self.scan_dirty = false;
        let scan_gen = self.scan_generation;

        let scope = self.prefs.branch_scope.clone();
        let use_mailmap = self.prefs.use_mailmap;
        let cache_dir = self.cache_dir.clone();
        let window_start_ts = self.active_window_since_ts();

        self.scan_progress = ScanProgress {
            phase: ScanPhase::ScanningHeaders,
            total_repos: 0,
            headers_done: 0,
            stats_done: 0,
        };
        cx.notify();

        let view_weak = cx.weak_entity();
        // Defer reading host callbacks (`GitHunk`) to the spawned foreground task so
        // callers like `GitHunk::open_activity` or `invalidate_activity_repo` never
        // trigger a re-entrant `entity.read(cx)` while `GitHunk` is being updated.
        cx.spawn(async move |_, cx| {
            let Ok(Some((backend, async_backend, sources))) = view_weak.update(cx, |view, cx| {
                if view.scan_generation != scan_gen {
                    return None;
                }
                let backend = (view.host.activity_backend)(cx);
                let async_backend = view
                    .host
                    .async_activity_backend
                    .as_ref()
                    .and_then(|f| f(cx));
                let sources = (view.host.repo_sources)(cx);
                view.last_repo_sources = Some(sources.clone());
                view.scan_progress.total_repos =
                    sources.open_paths.len() + sources.recent_paths.len();
                Some((backend, async_backend, sources))
            }) else {
                return;
            };

            let batch = if let Some(async_backend) = async_backend.as_ref() {
                resolve_repos_and_self_emails_async(
                    async_backend.as_ref(),
                    &sources.open_paths,
                    &sources.recent_paths,
                )
                .await
            } else {
                cx.background_executor()
                    .spawn({
                        let backend = backend.clone();
                        async move {
                            resolve_repos_and_self_emails(
                                backend.as_ref(),
                                &sources.open_paths,
                                &sources.recent_paths,
                            )
                        }
                    })
                    .await
            };

            let ready = match view_weak.update(cx, |view, cx| {
                if view.scan_generation != scan_gen {
                    return None;
                }
                view.repos = batch.entries;
                view.self_emails = batch.self_emails;
                view.apply_pending_targets();

                let ready = view.ready_repos();
                view.scan_progress = ScanProgress {
                    phase: if ready.is_empty() {
                        ScanPhase::Ready
                    } else {
                        ScanPhase::ScanningHeaders
                    },
                    total_repos: ready.len(),
                    headers_done: 0,
                    stats_done: 0,
                };
                if ready.is_empty() || view.aggregation.is_some() {
                    view.recompute_aggregation(cx);
                }
                cx.notify();
                Some(ready)
            }) {
                Ok(Some(ready)) => ready,
                _ => return,
            };

            if ready.is_empty() {
                return;
            }

            // Phase A: Fast headers across repositories (bounded concurrency)
            let concurrency = scan_concurrency();
            let cached_scans: HashMap<PathBuf, Arc<RepoActivityHeaderScan>> = view_weak
                .update(cx, |view, _| {
                    ready
                        .iter()
                        .filter_map(|(ctx, _)| {
                            view.memory_cache
                                .get_headers_any_fp_arc(&ctx.common_dir, &scope, use_mailmap)
                                .map(|scan| (ctx.common_dir.clone(), scan))
                        })
                        .collect()
                })
                .unwrap_or_default();

            let bg = cx.background_executor().clone();
            let header_tasks = ready
                .iter()
                .map(|(context, _)| {
                    let backend = backend.clone();
                    let async_backend = async_backend.clone();
                    let cache_dir = cache_dir.clone();
                    let context = context.clone();
                    let scope = scope.clone();
                    let cached_scan = cached_scans.get(&context.common_dir).cloned();
                    let bg = bg.clone();
                    async move {
                        if let Some(async_backend) = async_backend {
                            scan_repo_headers_or_cached_async(
                                async_backend.as_ref(),
                                Some(cache_dir.as_path()),
                                &context,
                                &scope,
                                use_mailmap,
                                cached_scan.as_ref().map(|scan| scan.refs_fingerprint),
                            )
                            .await
                        } else {
                            bg.spawn(async move {
                                scan_repo_headers_or_cached(
                                    backend.as_ref(),
                                    Some(cache_dir.as_path()),
                                    &context,
                                    &scope,
                                    use_mailmap,
                                    cached_scan.as_deref(),
                                )
                            })
                            .await
                        }
                    }
                })
                .collect::<Vec<_>>();
            let mut header_stream = stream::iter(header_tasks).buffer_unordered(concurrency);
            let recompute_interval = Duration::from_millis(250);
            let mut last_recompute = Instant::now();
            let mut headers_dirty = false;

            while let Some(outcome) = header_stream.next().await {
                let should_recompute = last_recompute.elapsed() >= recompute_interval;
                let should_continue = view_weak.update(cx, |view, cx| {
                    if view.scan_generation != scan_gen {
                        return false;
                    }
                    view.scan_progress.headers_done += 1;
                    match outcome.result {
                        Ok(Some(scan)) => {
                            view.memory_cache
                                .put_headers(scope.clone(), use_mailmap, scan);
                            headers_dirty = true;
                        }
                        Ok(None) => {}
                        Err(err) => {
                            log::warn!(
                                "Activity header scan failed for {}: {err}",
                                outcome.common_dir.display()
                            );
                        }
                    }
                    view.apply_pending_targets();
                    if should_recompute && headers_dirty {
                        view.recompute_aggregation(cx);
                        headers_dirty = false;
                        last_recompute = Instant::now();
                    }
                    cx.notify();
                    true
                });
                if !matches!(should_continue, Ok(true)) {
                    return;
                }
            }
            drop(header_stream);

            // Phase B: Line stats (disk cache hit + missing OIDs scan)
            let phase_b_inputs = match view_weak.update(cx, |view, cx| {
                if view.scan_generation != scan_gen {
                    return None;
                }
                if headers_dirty {
                    view.recompute_aggregation(cx);
                }
                view.scan_progress.phase = ScanPhase::ScanningLineStats;
                let mut tasks = Vec::new();
                let mut skipped_done = 0_usize;
                for (ctx, _) in &ready {
                    let Some(scan) = view.memory_cache.get_headers_any_fp_arc(
                        &ctx.common_dir,
                        &scope,
                        use_mailmap,
                    ) else {
                        continue;
                    };
                    let precomputed_missing = view
                        .memory_cache
                        .line_stats_for(&ctx.common_dir)
                        .map(|known| {
                            collect_missing_line_stat_oids(&scan.commits, known, window_start_ts)
                        });
                    if matches!(precomputed_missing.as_ref(), Some(missing) if missing.is_empty()) {
                        skipped_done += 1;
                        continue;
                    }
                    tasks.push((ctx.clone(), scan, precomputed_missing));
                }
                view.scan_progress.stats_done = skipped_done;
                cx.notify();
                Some(tasks)
            }) {
                Ok(Some(inputs)) => inputs,
                _ => return,
            };

            let stats_tasks = phase_b_inputs
                .into_iter()
                .map(|(context, scan, precomputed_missing)| {
                    let backend = backend.clone();
                    let async_backend = async_backend.clone();
                    let cache_dir = cache_dir.clone();
                    let scope = scope.clone();
                    let bg = bg.clone();
                    async move {
                        if let Some(async_backend) = async_backend {
                            load_or_scan_repo_line_stats_async(
                                async_backend.as_ref(),
                                &context,
                                &scan.commits,
                                precomputed_missing,
                                window_start_ts,
                                &scope,
                            )
                            .await
                        } else {
                            bg.spawn(async move {
                                load_or_scan_repo_line_stats(
                                    backend.as_ref(),
                                    &cache_dir,
                                    &context,
                                    &scan.commits,
                                    precomputed_missing,
                                    window_start_ts,
                                    &scope,
                                )
                            })
                            .await
                        }
                    }
                })
                .collect::<Vec<_>>();
            let mut stats_stream = stream::iter(stats_tasks).buffer_unordered(concurrency);
            let mut last_stats_recompute = Instant::now();
            let mut stats_dirty = false;

            while let Some(outcome) = stats_stream.next().await {
                let should_recompute = last_stats_recompute.elapsed() >= recompute_interval;
                let should_continue = view_weak.update(cx, |view, cx| {
                    if view.scan_generation != scan_gen {
                        return false;
                    }
                    view.scan_progress.stats_done += 1;
                    if let Some(err) = outcome.error {
                        log::warn!(
                            "Activity line stat scan warning for {}: {err}",
                            outcome.common_dir.display()
                        );
                    }
                    if !outcome.stats.is_empty() {
                        view.memory_cache
                            .merge_line_stats(&outcome.common_dir, outcome.stats);
                        stats_dirty = true;
                    }
                    if should_recompute && stats_dirty {
                        view.recompute_aggregation(cx);
                        stats_dirty = false;
                        last_stats_recompute = Instant::now();
                    }
                    cx.notify();
                    true
                });
                if !matches!(should_continue, Ok(true)) {
                    return;
                }
            }
            drop(stats_stream);

            let _ = view_weak.update(cx, |view, cx| {
                if view.scan_generation == scan_gen {
                    view.scan_progress.phase = ScanPhase::Ready;
                    if stats_dirty {
                        view.recompute_aggregation(cx);
                    }
                    if view.dimension == ActivityDimension::MonthlyReport {
                        view.load_monthly_reviews_async(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn start_line_stats_backfill(
        &mut self,
        window_start_ts: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        self.backfill_generation += 1;
        let backfill_gen = self.backfill_generation;
        let scope = self.prefs.branch_scope.clone();
        let use_mailmap = self.prefs.use_mailmap;
        let cache_dir = self.cache_dir.clone();

        let inputs = self
            .ready_repos()
            .into_iter()
            .filter_map(|(ctx, _)| {
                let scan = self.memory_cache.get_headers_any_fp_arc(
                    &ctx.common_dir,
                    &scope,
                    use_mailmap,
                )?;
                let precomputed_missing =
                    self.memory_cache
                        .line_stats_for(&ctx.common_dir)
                        .map(|known| {
                            collect_missing_line_stat_oids(&scan.commits, known, window_start_ts)
                        });
                if matches!(precomputed_missing.as_ref(), Some(missing) if missing.is_empty()) {
                    return None;
                }
                Some((ctx, scan, precomputed_missing))
            })
            .collect::<Vec<_>>();
        if inputs.is_empty() {
            return;
        }

        let view_weak = cx.weak_entity();
        let concurrency = scan_concurrency();
        cx.spawn(async move |_, cx| {
            let Ok(Some((backend, async_backend))) = view_weak.update(cx, |view, cx| {
                (view.backfill_generation == backfill_gen).then(|| {
                    (
                        (view.host.activity_backend)(cx),
                        view.host
                            .async_activity_backend
                            .as_ref()
                            .and_then(|f| f(cx)),
                    )
                })
            }) else {
                return;
            };
            let bg = cx.background_executor().clone();
            let tasks = inputs
                .into_iter()
                .map(|(context, scan, precomputed_missing)| {
                    let backend = backend.clone();
                    let async_backend = async_backend.clone();
                    let cache_dir = cache_dir.clone();
                    let scope = scope.clone();
                    let bg = bg.clone();
                    async move {
                        if let Some(async_backend) = async_backend {
                            load_or_scan_repo_line_stats_async(
                                async_backend.as_ref(),
                                &context,
                                &scan.commits,
                                precomputed_missing,
                                window_start_ts,
                                &scope,
                            )
                            .await
                        } else {
                            bg.spawn(async move {
                                load_or_scan_repo_line_stats(
                                    backend.as_ref(),
                                    &cache_dir,
                                    &context,
                                    &scan.commits,
                                    precomputed_missing,
                                    window_start_ts,
                                    &scope,
                                )
                            })
                            .await
                        }
                    }
                })
                .collect::<Vec<_>>();
            let mut stream = stream::iter(tasks).buffer_unordered(concurrency);
            let recompute_interval = Duration::from_millis(250);
            let mut last_recompute = Instant::now();
            let mut dirty = false;

            while let Some(outcome) = stream.next().await {
                let should_recompute = last_recompute.elapsed() >= recompute_interval;
                let ok = view_weak.update(cx, |view, cx| {
                    if view.backfill_generation != backfill_gen {
                        return false;
                    }
                    if !outcome.stats.is_empty() {
                        view.memory_cache
                            .merge_line_stats(&outcome.common_dir, outcome.stats);
                        dirty = true;
                    }
                    if should_recompute && dirty {
                        view.recompute_aggregation(cx);
                        dirty = false;
                        last_recompute = Instant::now();
                    }
                    cx.notify();
                    true
                });
                if !matches!(ok, Ok(true)) {
                    return;
                }
            }
            if dirty {
                let _ = view_weak.update(cx, |view, cx| {
                    if view.backfill_generation == backfill_gen {
                        view.recompute_aggregation(cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn load_monthly_reviews_async(&mut self, cx: &mut Context<Self>) {
        self.monthly_generation += 1;
        let monthly_gen = self.monthly_generation;
        let (start_date, end_date) = self.time_range.resolve_bounds(Local::now().date_naive());
        let view_weak = cx.weak_entity();
        // Defer reading host callbacks (`GitHunk`) to the spawned foreground task so
        // callers like `GitHunk::open_activity` or Hub nav clicks never trigger a
        // re-entrant `entity.read(cx)` while `GitHunk` is being updated.
        cx.spawn(async move |_, cx| {
            let Ok(Some((store_opt, async_store_opt))) = view_weak.update(cx, |view, cx| {
                let current_bounds = view.time_range.resolve_bounds(Local::now().date_naive());
                if view.monthly_generation != monthly_gen
                    || current_bounds != (start_date, end_date)
                {
                    return None;
                }
                let async_store = view.host.async_review_store.as_ref().and_then(|f| f(cx));
                let sync_store = async_store
                    .is_none()
                    .then(|| (view.host.ledger_store)(cx))
                    .flatten();
                Some((sync_store, async_store))
            }) else {
                return;
            };
            let records = if let Some(async_store) = async_store_opt {
                load_reviews_in_range_async(async_store.as_ref(), start_date, end_date).await
            } else if let Some(store) = store_opt {
                cx.background_executor()
                    .spawn(
                        async move { load_reviews_in_range(store.as_ref(), start_date, end_date) },
                    )
                    .await
            } else {
                Vec::new()
            };
            let _ = view_weak.update(cx, |view, cx| {
                let current_bounds = view.time_range.resolve_bounds(Local::now().date_naive());
                if view.monthly_generation != monthly_gen
                    || current_bounds != (start_date, end_date)
                {
                    return;
                }
                view.monthly_reviews = records;
                view.monthly_reviews_loaded_for = Some((start_date, end_date));
                view.recompute_aggregation_async(false, false, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn recompute_aggregation(&mut self, cx: &mut Context<Self>) {
        self.recompute_aggregation_async(true, false, cx);
    }

    pub(super) fn recompute_aggregation_async(
        &mut self,
        notify_pet: bool,
        show_skeleton: bool,
        cx: &mut Context<Self>,
    ) {
        self.aggregation_generation += 1;
        let agg_gen = self.aggregation_generation;
        if show_skeleton {
            self.aggregation_loading = true;
            cx.notify();
        }

        let ready = self.ready_repos();
        let scope = self.prefs.branch_scope.clone();
        let use_mailmap = self.prefs.use_mailmap;
        let include_merges = self.prefs.include_merges;
        let empty_stats = Arc::new(HashMap::new());
        let owned_inputs = ready
            .into_iter()
            .filter_map(|(ctx, name)| {
                let scan = self.memory_cache.get_headers_any_fp_arc(
                    &ctx.common_dir,
                    &scope,
                    use_mailmap,
                )?;
                let stats = self
                    .memory_cache
                    .line_stats_arc(&ctx.common_dir)
                    .unwrap_or_else(|| Arc::clone(&empty_stats));
                Some((ctx.common_dir, ctx.work_dir, name, scan, stats))
            })
            .collect::<Vec<_>>();

        let alias_groups = self.prefs.author_alias_groups.clone();
        let self_emails = self.self_emails.clone();
        let dimension = self.dimension;
        let time_range = self.time_range;
        let metric = self.metric;
        let week_start = self.prefs.week_start;
        let date_basis = self.prefs.date_basis;
        let large_commit_threshold = self.prefs.large_commit_threshold;
        let selected_repos = self.selected_repos.clone();
        let selected_authors = match dimension {
            ActivityDimension::Author if !self.selected_authors.is_empty() => {
                Some(self.selected_authors.clone())
            }
            _ => None,
        };
        let selected_date = self.selected_date;
        let today = Local::now().date_naive();
        let compute_monthly = dimension == ActivityDimension::MonthlyReport;
        let monthly_reviews = if compute_monthly {
            self.monthly_reviews.clone()
        } else {
            Vec::new()
        };
        let compute_summary = notify_pet && self.host.on_activity_summary.is_some();

        let view_weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            // Defer resolving repo IDs via host callbacks (`GitHunk`) to the spawned
            // foreground task so callers inside `&mut GitHunk` never trigger a
            // re-entrant `entity.read(cx)`.
            let selected_repo_ids = if let Some(selected_dirs) = selected_repos.as_ref() {
                let Ok(Some(ids)) = view_weak.update(cx, |view, cx| {
                    if view.aggregation_generation != agg_gen {
                        return None;
                    }
                    Some(
                        owned_inputs
                            .iter()
                            .filter(|(common_dir, _, _, _, _)| selected_dirs.contains(common_dir))
                            .filter_map(|(_, work_dir, _, _, _)| {
                                (view.host.resolve_repo_id_for_path)(work_dir, cx)
                            })
                            .collect::<HashSet<_>>(),
                    )
                }) else {
                    return;
                };
                Some(ids)
            } else {
                None
            };
            let output = cx
                .background_executor()
                .spawn(async move {
                    let resolver = AuthorIdentityResolver::new(&alias_groups, &self_emails);
                    let me_canonical_ids = resolver.me_canonical_ids();
                    let mut repo_commit_counts = HashMap::with_capacity(owned_inputs.len());
                    for (common_dir, _, _, scan, _) in &owned_inputs {
                        let count = if include_merges {
                            scan.commits.len() as u64
                        } else {
                            scan.commits.iter().filter(|c| !c.is_merge).count() as u64
                        };
                        repo_commit_counts.insert(common_dir.clone(), count);
                    }
                    let inputs = owned_inputs
                        .iter()
                        .map(|(common_dir, work_dir, display_name, scan, line_stats)| {
                            RepoActivityInput {
                                common_dir: common_dir.as_path(),
                                work_dir: work_dir.as_path(),
                                display_name: display_name.as_str(),
                                scan: scan.as_ref(),
                                line_stats: line_stats.as_ref(),
                            }
                        })
                        .collect::<Vec<_>>();
                    let has_inputs = !inputs.is_empty();
                    let agg = aggregate_activity(
                        &inputs,
                        &resolver,
                        &ActivityFilter {
                            dimension,
                            time_range,
                            metric,
                            week_start,
                            date_basis,
                            include_merges,
                            selected_repos: selected_repos.clone(),
                            selected_authors,
                            selected_date,
                            today,
                        },
                    );
                    let monthly_report = compute_monthly.then(|| {
                        let (start_date, end_date) = time_range.resolve_bounds(today);
                        build_monthly_report(
                            &inputs,
                            &monthly_reviews,
                            &resolver,
                            &MonthlyReportFilter {
                                start_date,
                                end_date,
                                include_merges,
                                date_basis,
                                large_commit_threshold,
                                selected_repos,
                                selected_repo_ids,
                            },
                        )
                    });
                    let activity_summary = compute_summary.then(|| {
                        build_activity_summary_snapshot(&inputs, &resolver, date_basis, None)
                    });
                    (
                        agg,
                        repo_commit_counts,
                        me_canonical_ids,
                        monthly_report,
                        activity_summary,
                        has_inputs,
                    )
                })
                .await;

            let _ = view_weak.update(cx, |view, cx| {
                if view.aggregation_generation != agg_gen {
                    return;
                }
                let (
                    agg,
                    repo_commit_counts,
                    me_canonical_ids,
                    monthly_report,
                    activity_summary,
                    has_inputs,
                ) = output;
                view.repo_commit_counts = repo_commit_counts;
                view.me_canonical_ids = me_canonical_ids;
                let needs_backfill = !agg.line_stats_complete
                    && matches!(view.scan_progress.phase, ScanPhase::Ready)
                    && has_inputs;
                view.aggregation = Some(Arc::new(agg));
                view.aggregation_loading = false;

                if let Some(report) = monthly_report {
                    view.monthly_report = report;
                    view.monthly_report_dirty = false;
                    view.sync_report_table(cx);
                } else {
                    view.monthly_report_dirty = true;
                }

                if let Some(summary) = activity_summary
                    && let Some(on_summary) = &view.host.on_activity_summary
                {
                    on_summary(summary, cx);
                }

                if needs_backfill {
                    let since = view.active_window_since_ts();
                    view.start_line_stats_backfill(since, cx);
                }

                if let Some(date) = view.selected_date {
                    view.load_day_details_for(date, cx);
                } else {
                    view.day_details.clear();
                    view.day_detail_loading = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn sync_report_table(&mut self, cx: &mut Context<Self>) {
        let rows = self.monthly_report.rows.clone();
        let widths = self.report_column_widths;
        let selected_member = self.selected_monthly_member.clone();
        let labels = self.labels.clone();
        self.report_table.update(cx, |state, cx| {
            state
                .delegate_mut()
                .sync(rows, widths, selected_member.as_deref(), labels);
            state.refresh(cx);
            if let Some(id) = selected_member.as_deref() {
                if let Some(ix) = state.delegate().row_index_of(id) {
                    state.set_selected_row(ix, cx);
                } else {
                    state.clear_selection(cx);
                }
            } else {
                state.clear_selection(cx);
            }
        });
    }

    pub(super) fn load_day_details_for(&mut self, date: NaiveDate, cx: &mut Context<Self>) {
        let ready = self.ready_repos();
        let resolver = self.identity_resolver();
        let empty_stats = HashMap::new();
        let scope = &self.prefs.branch_scope;
        let use_mailmap = self.prefs.use_mailmap;
        let mut owned_inputs = Vec::new();
        for (ctx, name) in &ready {
            if let Some(scan) =
                self.memory_cache
                    .get_headers_any_fp(&ctx.common_dir, scope, use_mailmap)
            {
                let stats = self
                    .memory_cache
                    .line_stats_for(&ctx.common_dir)
                    .unwrap_or(&empty_stats);
                owned_inputs.push((
                    ctx.common_dir.as_path(),
                    ctx.work_dir.as_path(),
                    name.as_str(),
                    scan,
                    stats,
                ));
            }
        }
        let inputs: Vec<RepoActivityInput<'_>> = owned_inputs
            .into_iter()
            .map(
                |(common_dir, work_dir, display_name, scan, line_stats)| RepoActivityInput {
                    common_dir,
                    work_dir,
                    display_name,
                    scan,
                    line_stats,
                },
            )
            .collect();
        let selected_repos_filter = self.selected_repos.clone();
        let selected_authors_filter = match self.dimension {
            ActivityDimension::Author if !self.selected_authors.is_empty() => {
                Some(self.selected_authors.clone())
            }
            _ => None,
        };
        let today = Local::now().date_naive();
        let refs = collect_day_commits(
            &inputs,
            &resolver,
            &ActivityFilter {
                dimension: self.dimension,
                time_range: self.time_range,
                metric: self.metric,
                week_start: self.prefs.week_start,
                date_basis: self.prefs.date_basis,
                include_merges: self.prefs.include_merges,
                selected_repos: selected_repos_filter,
                selected_authors: selected_authors_filter,
                selected_date: Some(date),
                today,
            },
            date,
        );
        self.day_detail_generation += 1;
        let detail_gen = self.day_detail_generation;
        if refs.is_empty() {
            self.day_details.clear();
            self.day_detail_loading = false;
            return;
        }

        let contexts: HashMap<PathBuf, RepoContext> = self
            .ready_repos()
            .into_iter()
            .map(|(ctx, _)| (ctx.common_dir.clone(), ctx))
            .collect();
        let use_mailmap = self.prefs.use_mailmap;
        self.day_detail_loading = true;
        let view_weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let Ok(Some((backend, async_backend))) = view_weak.update(cx, |view, cx| {
                (view.day_detail_generation == detail_gen && view.selected_date == Some(date)).then(
                    || {
                        (
                            (view.host.activity_backend)(cx),
                            view.host
                                .async_activity_backend
                                .as_ref()
                                .and_then(|f| f(cx)),
                        )
                    },
                )
            }) else {
                return;
            };
            let details = if let Some(async_backend) = async_backend {
                load_day_commit_details_async(async_backend.as_ref(), &contexts, &refs, use_mailmap)
                    .await
            } else {
                cx.background_executor()
                    .spawn(async move {
                        load_day_commit_details(backend.as_ref(), &contexts, &refs, use_mailmap)
                    })
                    .await
            };
            let _ = view_weak.update(cx, |view, cx| {
                if view.day_detail_generation != detail_gen || view.selected_date != Some(date) {
                    return;
                }
                view.day_detail_loading = false;
                view.day_details = details;
                cx.notify();
            });
        })
        .detach();
    }
}
