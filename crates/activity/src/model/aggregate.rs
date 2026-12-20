use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TrendKey {
    Daily(NaiveDate),
    Weekly(i32, u32),
    Monthly(i32, u32),
}

impl TrendKey {
    fn label(self) -> String {
        match self {
            Self::Daily(date) => format!("{:02}-{:02}", date.month(), date.day()),
            Self::Weekly(year, week) => format!("{year:04}-W{week:02}"),
            Self::Monthly(year, month) => format!("{year:04}-{month:02}"),
        }
    }
}

#[derive(Default)]
pub(super) struct DayAccumulator {
    commits: u32,
    insertions: u64,
    deletions: u64,
    /// Breakdown entity index (repo index or canonical author index) -> commit count
    breakdown_counts: HashMap<usize, u32>,
}

#[derive(Default)]
pub(super) struct RepoRankAccum {
    commits: u64,
    insertions: u64,
    deletions: u64,
    active_dates: BTreeSet<NaiveDate>,
    last_date: Option<NaiveDate>,
    latest_ts: Option<i64>,
}

pub(super) struct AuthorAccum {
    canonical_id: String,
    display_name: String,
    emails: BTreeSet<String>,
    is_me: bool,
    alias_group_id: Option<String>,
    catalog_commits: u64,
    rank_commits: u64,
    insertions: u64,
    deletions: u64,
    active_dates: BTreeSet<NaiveDate>,
    last_date: Option<NaiveDate>,
    latest_ts: Option<i64>,
}

#[derive(Default)]
pub(super) struct TrendAccum {
    commits: u64,
    insertions: u64,
    deletions: u64,
}

#[derive(Clone, Copy)]
pub(super) struct ResolvedAuthorSlot {
    author_ix: usize,
    matches_filter: bool,
}

pub fn aggregate_activity(
    inputs: &[RepoActivityInput<'_>],
    resolver: &AuthorIdentityResolver,
    filter: &ActivityFilter,
) -> AggregatedActivity {
    let (range_start, range_end) = filter.time_range.resolve_bounds(filter.today);
    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());
    let mut available_years_set = BTreeSet::new();

    // Dense author table: resolved once per repo's distinct authors, then
    // indexed in O(1) with zero String clones inside the commit loop.
    let mut author_id_to_ix: HashMap<String, usize> = HashMap::new();
    let mut authors: Vec<AuthorAccum> = Vec::new();

    let mut day_map: HashMap<NaiveDate, DayAccumulator> = HashMap::new();
    let mut repo_accums: Vec<(usize, RepoRankAccum)> = Vec::new();
    let mut trend_map: BTreeMap<TrendKey, TrendAccum> = BTreeMap::new();
    let mut weekday_buckets: [WeekdayBucket; 7] = std::array::from_fn(|ix| WeekdayBucket {
        weekday_ix: ix,
        commits: 0,
        insertions: 0,
        deletions: 0,
    });
    let mut hour_buckets: [HourBucket; 24] = std::array::from_fn(|hour| HourBucket {
        hour: hour as u32,
        commits: 0,
        insertions: 0,
        deletions: 0,
    });

    let mut total_commits = 0_u64;
    let mut total_insertions = 0_u64;
    let mut total_deletions = 0_u64;
    let mut total_files_changed = 0_u64;
    let mut active_dates = BTreeSet::new();
    let mut last_global_active_date: Option<NaiveDate> = None;
    let mut line_stats_covered_commits = 0_usize;
    let mut line_stats_total_commits = 0_usize;

    let range_span_days = (range_end - range_start).num_days().max(0) + 1;
    let daily_trend = match filter.time_range {
        ActivityTimeRange::Last30Days | ActivityTimeRange::Month { .. } => true,
        ActivityTimeRange::Custom { .. } => range_span_days <= 35,
        ActivityTimeRange::Last90Days
        | ActivityTimeRange::Last12Months
        | ActivityTimeRange::Year(_) => false,
    };
    let weekly_trend = match filter.time_range {
        ActivityTimeRange::Last90Days => true,
        ActivityTimeRange::Custom { .. } => range_span_days > 35 && range_span_days <= 120,
        _ => false,
    };

    let breakdown_by_author = filter.dimension == ActivityDimension::Repository
        || filter
            .selected_repos
            .as_ref()
            .is_some_and(|set| set.len() == 1)
        || (filter.selected_repos.is_none() && inputs.len() == 1);

    for (repo_ix, input) in inputs.iter().enumerate() {
        let repo_selected = filter
            .selected_repos
            .as_ref()
            .is_none_or(|set| set.contains(input.common_dir));

        let repo_rank_slot = if repo_selected {
            let slot = repo_accums.len();
            repo_accums.push((repo_ix, RepoRankAccum::default()));
            Some(slot)
        } else {
            None
        };

        // Pre-resolve every distinct author in this repo to a dense index once.
        let resolved_slots: Vec<ResolvedAuthorSlot> = if repo_selected {
            input
                .scan
                .authors
                .iter()
                .map(|raw| {
                    let key = resolver.resolve(&raw.name, &raw.email);
                    let normalized_email = raw.email.trim().to_lowercase();
                    let matches_filter = filter
                        .selected_authors
                        .as_ref()
                        .is_none_or(|set| set.contains(&key.canonical_id));
                    let author_ix = if let Some(&existing) = author_id_to_ix.get(&key.canonical_id)
                    {
                        if !normalized_email.is_empty() {
                            authors[existing].emails.insert(normalized_email);
                        }
                        existing
                    } else {
                        let idx = authors.len();
                        let display_name = key.preferred_display_name.unwrap_or_else(|| {
                            if raw.name.trim().is_empty() {
                                raw.email.trim().to_owned()
                            } else {
                                raw.name.trim().to_owned()
                            }
                        });
                        let mut emails = BTreeSet::new();
                        if !normalized_email.is_empty() {
                            emails.insert(normalized_email);
                        }
                        author_id_to_ix.insert(key.canonical_id.clone(), idx);
                        authors.push(AuthorAccum {
                            canonical_id: key.canonical_id,
                            display_name,
                            emails,
                            is_me: key.is_me,
                            alias_group_id: key.alias_group_id,
                            catalog_commits: 0,
                            rank_commits: 0,
                            insertions: 0,
                            deletions: 0,
                            active_dates: BTreeSet::new(),
                            last_date: None,
                            latest_ts: None,
                        });
                        idx
                    };
                    ResolvedAuthorSlot {
                        author_ix,
                        matches_filter,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        for commit in &input.scan.commits {
            if commit.is_merge && !filter.include_merges {
                continue;
            }
            let ts = match filter.date_basis {
                ActivityDateBasis::AuthorDate => commit.authored_ts,
                ActivityDateBasis::CommitterDate => commit.committed_ts,
            };
            let Some((date, hour)) = date_and_hour_with_offset(ts, local_offset_secs) else {
                continue;
            };
            available_years_set.insert(date.year());

            if !repo_selected || date < range_start || date > range_end {
                continue;
            }

            let Some(&slot) = resolved_slots.get(commit.author_ix as usize) else {
                continue;
            };

            authors[slot.author_ix].catalog_commits += 1;

            if !slot.matches_filter {
                continue;
            }

            let stats = input.line_stats.get(&commit.oid);
            let (ins, del, files) = stats
                .map(|s| {
                    (
                        u64::from(s.insertions),
                        u64::from(s.deletions),
                        u64::from(s.files_changed),
                    )
                })
                .unwrap_or((0, 0, 0));

            line_stats_total_commits += 1;
            if stats.is_some() {
                line_stats_covered_commits += 1;
            }

            total_commits += 1;
            total_insertions = total_insertions.saturating_add(ins);
            total_deletions = total_deletions.saturating_add(del);
            total_files_changed = total_files_changed.saturating_add(files);
            if last_global_active_date != Some(date) {
                active_dates.insert(date);
                last_global_active_date = Some(date);
            }

            // Daily bucket (no per-commit heap allocations)
            let day_entry = day_map.entry(date).or_default();
            day_entry.commits = day_entry.commits.saturating_add(1);
            day_entry.insertions = day_entry.insertions.saturating_add(ins);
            day_entry.deletions = day_entry.deletions.saturating_add(del);
            let breakdown_ix = if breakdown_by_author {
                slot.author_ix
            } else {
                repo_ix
            };
            *day_entry.breakdown_counts.entry(breakdown_ix).or_insert(0) += 1;

            // Repo rank
            if let Some(rank_slot) = repo_rank_slot {
                let repo_acc = &mut repo_accums[rank_slot].1;
                repo_acc.commits += 1;
                repo_acc.insertions = repo_acc.insertions.saturating_add(ins);
                repo_acc.deletions = repo_acc.deletions.saturating_add(del);
                if repo_acc.last_date != Some(date) {
                    repo_acc.active_dates.insert(date);
                    repo_acc.last_date = Some(date);
                }
                repo_acc.latest_ts = Some(repo_acc.latest_ts.map_or(ts, |prev| prev.max(ts)));
            }

            // Author rank (O(1) array indexing)
            let author_acc = &mut authors[slot.author_ix];
            author_acc.rank_commits += 1;
            author_acc.insertions = author_acc.insertions.saturating_add(ins);
            author_acc.deletions = author_acc.deletions.saturating_add(del);
            if author_acc.last_date != Some(date) {
                author_acc.active_dates.insert(date);
                author_acc.last_date = Some(date);
            }
            author_acc.latest_ts = Some(author_acc.latest_ts.map_or(ts, |prev| prev.max(ts)));

            // Trend buckets (Copy key, zero String allocation)
            let trend_key = if daily_trend {
                TrendKey::Daily(date)
            } else if weekly_trend {
                let iso = date.iso_week();
                TrendKey::Weekly(iso.year(), iso.week())
            } else {
                TrendKey::Monthly(date.year(), date.month())
            };
            let trend_entry = trend_map.entry(trend_key).or_default();
            trend_entry.commits += 1;
            trend_entry.insertions = trend_entry.insertions.saturating_add(ins);
            trend_entry.deletions = trend_entry.deletions.saturating_add(del);

            // Weekday & Hour
            let wd_ix = date.weekday().num_days_from_monday() as usize;
            let wd_bucket = &mut weekday_buckets[wd_ix];
            wd_bucket.commits += 1;
            wd_bucket.insertions = wd_bucket.insertions.saturating_add(ins);
            wd_bucket.deletions = wd_bucket.deletions.saturating_add(del);

            let hr_bucket = &mut hour_buckets[hour as usize];
            hr_bucket.commits += 1;
            hr_bucket.insertions = hr_bucket.insertions.saturating_add(ins);
            hr_bucket.deletions = hr_bucket.deletions.saturating_add(del);
        }
    }

    // Seed zero-value trend buckets for contiguous charts
    seed_trend_buckets(
        &mut trend_map,
        range_start,
        range_end,
        daily_trend,
        weekly_trend,
    );
    let trend_buckets = trend_map
        .into_iter()
        .map(|(key, acc)| TrendBucket {
            label: key.label(),
            commits: acc.commits,
            insertions: acc.insertions,
            deletions: acc.deletions,
        })
        .collect();

    let mut non_zero_values = Vec::with_capacity(day_map.len());
    let mut peak_day: Option<(NaiveDate, u32)> = None;

    for (&date, acc) in &day_map {
        if acc.commits > 0
            && peak_day.is_none_or(|(best_date, best)| {
                acc.commits > best || (acc.commits == best && date > best_date)
            })
        {
            peak_day = Some((date, acc.commits));
        }
        let metric_val = match filter.metric {
            ActivityMetric::Commits => u64::from(acc.commits),
            ActivityMetric::Lines => acc.insertions.saturating_add(acc.deletions),
        };
        if metric_val > 0 {
            non_zero_values.push(metric_val);
        }
    }
    non_zero_values.sort_unstable();

    // Build heatmap grid using compact day accumulators
    let heatmap = Arc::new(build_heatmap_grid(
        range_start,
        range_end,
        filter.today,
        filter.week_start,
        filter.metric,
        &non_zero_values,
        &day_map,
        |idx| {
            if breakdown_by_author {
                authors
                    .get(idx)
                    .map(|a| a.display_name.as_str())
                    .unwrap_or("")
            } else {
                inputs.get(idx).map(|i| i.display_name).unwrap_or("")
            }
        },
    ));

    let effective_end = range_end.min(filter.today);
    let elapsed_days = if effective_end >= range_start {
        (effective_end - range_start).num_days() as u32 + 1
    } else {
        0
    };
    let streaks = compute_streaks(&active_dates, range_start, range_end, filter.today);

    let mut repo_ranks = repo_accums
        .into_iter()
        .map(|(repo_ix, acc)| {
            let input = &inputs[repo_ix];
            RepoRankItem {
                common_dir: input.common_dir.to_path_buf(),
                work_dir: input.work_dir.to_path_buf(),
                display_name: input.display_name.to_owned(),
                commit_count: acc.commits,
                insertions: acc.insertions,
                deletions: acc.deletions,
                active_days: acc.active_dates.len() as u32,
                latest_ts: acc.latest_ts,
            }
        })
        .collect::<Vec<_>>();
    repo_ranks.sort_by(|left, right| {
        right
            .commit_count
            .cmp(&left.commit_count)
            .then_with(|| cmp_ignore_case(&left.display_name, &right.display_name))
    });

    let mut author_ranks = Vec::new();
    let mut all_authors = Vec::new();
    for acc in authors {
        let emails: Vec<String> = acc.emails.into_iter().collect();
        if acc.catalog_commits > 0 {
            all_authors.push(CanonicalAuthorInfo {
                canonical_id: acc.canonical_id.clone(),
                display_name: acc.display_name.clone(),
                emails: emails.clone(),
                commit_count: acc.catalog_commits,
                is_me: acc.is_me,
                alias_group_id: acc.alias_group_id.clone(),
            });
        }
        if acc.rank_commits > 0 {
            author_ranks.push(AuthorRankItem {
                canonical_id: acc.canonical_id,
                display_name: acc.display_name,
                emails,
                is_me: acc.is_me,
                alias_group_id: acc.alias_group_id,
                commit_count: acc.rank_commits,
                insertions: acc.insertions,
                deletions: acc.deletions,
                active_days: acc.active_dates.len() as u32,
                latest_ts: acc.latest_ts,
            });
        }
    }
    author_ranks.sort_by(|left, right| {
        right
            .commit_count
            .cmp(&left.commit_count)
            .then_with(|| cmp_ignore_case(&left.display_name, &right.display_name))
    });
    all_authors.sort_by(|left, right| {
        right
            .is_me
            .cmp(&left.is_me)
            .then_with(|| right.commit_count.cmp(&left.commit_count))
            .then_with(|| cmp_ignore_case(&left.display_name, &right.display_name))
    });

    let mut available_years = available_years_set.into_iter().collect::<Vec<_>>();
    available_years.sort_by(|left, right| right.cmp(left));

    AggregatedActivity {
        range_start,
        range_end,
        total_commits,
        total_insertions,
        total_deletions,
        total_files_changed,
        active_days: active_dates.len() as u32,
        elapsed_days,
        streaks,
        peak_day,
        heatmap,
        repo_ranks,
        author_ranks,
        all_authors,
        available_years,
        trend_buckets,
        weekday_buckets,
        hour_buckets,
        line_stats_complete: line_stats_covered_commits == line_stats_total_commits,
        line_stats_covered_commits,
        line_stats_total_commits,
    }
}

/// Collects commit references on demand for a single clicked calendar day,
/// avoiding retaining per-commit allocations for all 365 days in memory.
pub fn collect_day_commits(
    inputs: &[RepoActivityInput<'_>],
    resolver: &AuthorIdentityResolver,
    filter: &ActivityFilter,
    target_date: NaiveDate,
) -> Vec<DayCommitRef> {
    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());
    let mut refs = Vec::new();

    for input in inputs {
        if let Some(selected_repos) = &filter.selected_repos
            && !selected_repos.contains(input.common_dir)
        {
            continue;
        }
        let repo_common_arc: Arc<Path> = Arc::from(input.common_dir);
        let repo_work_arc: Arc<Path> = Arc::from(input.work_dir);
        let repo_name_arc: Arc<str> = Arc::from(input.display_name);
        let mut resolved_cache: HashMap<u32, (Arc<str>, Arc<str>, bool)> = HashMap::new();

        for commit in &input.scan.commits {
            if commit.is_merge && !filter.include_merges {
                continue;
            }
            let ts = match filter.date_basis {
                ActivityDateBasis::AuthorDate => commit.authored_ts,
                ActivityDateBasis::CommitterDate => commit.committed_ts,
            };
            let Some((date, _)) = date_and_hour_with_offset(ts, local_offset_secs) else {
                continue;
            };
            if date != target_date {
                continue;
            }
            let (author_id, author_name, matches) =
                resolved_cache.entry(commit.author_ix).or_insert_with(|| {
                    let Some(raw) = input.scan.authors.get(commit.author_ix as usize) else {
                        return (Arc::from(""), Arc::from(""), false);
                    };
                    let key = resolver.resolve(&raw.name, &raw.email);
                    let display_name = key.preferred_display_name.unwrap_or_else(|| {
                        if raw.name.trim().is_empty() {
                            raw.email.trim().to_owned()
                        } else {
                            raw.name.trim().to_owned()
                        }
                    });
                    let matches = filter
                        .selected_authors
                        .as_ref()
                        .is_none_or(|set| set.contains(&key.canonical_id));
                    (
                        Arc::from(key.canonical_id.as_str()),
                        Arc::from(display_name.as_str()),
                        matches,
                    )
                });
            if !*matches {
                continue;
            }
            let stats = input
                .line_stats
                .get(&commit.oid)
                .copied()
                .unwrap_or_default();
            refs.push(DayCommitRef {
                repo_common_dir: Arc::clone(&repo_common_arc),
                repo_work_dir: Arc::clone(&repo_work_arc),
                repo_name: Arc::clone(&repo_name_arc),
                oid: commit.oid,
                author_id: Arc::clone(author_id),
                author_name: Arc::clone(author_name),
                timestamp: ts,
                insertions: stats.insertions,
                deletions: stats.deletions,
            });
        }
    }

    refs.sort_by_key(|item| std::cmp::Reverse(item.timestamp));
    refs
}

pub(super) fn seed_trend_buckets(
    trend_map: &mut BTreeMap<TrendKey, TrendAccum>,
    range_start: NaiveDate,
    range_end: NaiveDate,
    daily_trend: bool,
    weekly_trend: bool,
) {
    let mut cursor = range_start;
    while cursor <= range_end {
        let key = if daily_trend {
            TrendKey::Daily(cursor)
        } else if weekly_trend {
            let iso = cursor.iso_week();
            TrendKey::Weekly(iso.year(), iso.week())
        } else {
            TrendKey::Monthly(cursor.year(), cursor.month())
        };
        trend_map.entry(key).or_default();
        if daily_trend || weekly_trend {
            let Some(next) = cursor.succ_opt() else {
                break;
            };
            cursor = next;
        } else {
            let (ny, nm) = if cursor.month() == 12 {
                (cursor.year() + 1, 1)
            } else {
                (cursor.year(), cursor.month() + 1)
            };
            let Some(next) = NaiveDate::from_ymd_opt(ny, nm, 1) else {
                break;
            };
            cursor = next;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_heatmap_grid<'a>(
    range_start: NaiveDate,
    range_end: NaiveDate,
    today: NaiveDate,
    week_start: ActivityWeekStart,
    metric: ActivityMetric,
    non_zero_sorted: &[u64],
    day_map: &HashMap<NaiveDate, DayAccumulator>,
    resolve_name: impl Fn(usize) -> &'a str,
) -> HeatmapGrid {
    let mut grid_start = range_start;
    while grid_start.weekday() != week_start.first_weekday() {
        let Some(prev) = grid_start.pred_opt() else {
            break;
        };
        grid_start = prev;
    }

    let mut grid_end = range_end;
    while grid_end.weekday() != week_start.last_weekday() {
        let Some(next) = grid_end.succ_opt() else {
            break;
        };
        grid_end = next;
    }

    let thresholds = compute_thresholds(metric, non_zero_sorted);
    let mut weeks = Vec::new();
    let mut cursor = grid_start;

    while cursor <= grid_end {
        let week_cells: [HeatmapCell; 7] = std::array::from_fn(|_| {
            let date = cursor;
            cursor = cursor.succ_opt().unwrap_or(cursor);

            let kind = if date < range_start || date > range_end {
                HeatmapCellKind::OutOfRange
            } else if date > today {
                HeatmapCellKind::Future
            } else {
                HeatmapCellKind::InRange
            };

            if kind != HeatmapCellKind::InRange {
                return HeatmapCell {
                    date,
                    kind,
                    commit_count: 0,
                    insertions: 0,
                    deletions: 0,
                    level: HeatmapLevel::Zero,
                    top_breakdown: Vec::new(),
                };
            }

            let Some(day) = day_map.get(&date) else {
                return HeatmapCell {
                    date,
                    kind,
                    commit_count: 0,
                    insertions: 0,
                    deletions: 0,
                    level: HeatmapLevel::Zero,
                    top_breakdown: Vec::new(),
                };
            };

            let mut top_refs: Vec<(&str, u32)> = day
                .breakdown_counts
                .iter()
                .map(|(&idx, &count)| (resolve_name(idx), count))
                .collect();
            top_refs.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(right.0)));
            top_refs.truncate(3);
            let top_breakdown = top_refs
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect();

            let val = match metric {
                ActivityMetric::Commits => u64::from(day.commits),
                ActivityMetric::Lines => day.insertions.saturating_add(day.deletions),
            };
            let level = level_for_thresholds(val, thresholds);

            HeatmapCell {
                date,
                kind,
                commit_count: day.commits,
                insertions: day.insertions,
                deletions: day.deletions,
                level,
                top_breakdown,
            }
        });
        weeks.push(week_cells);
        if cursor <= weeks.last().expect("non-empty week")[6].date {
            break;
        }
    }

    let mut month_labels = Vec::new();
    for (week_ix, week) in weeks.iter().enumerate() {
        if let Some(first_of_month) = week
            .iter()
            .find(|cell| cell.kind != HeatmapCellKind::OutOfRange && cell.date.day() == 1)
        {
            month_labels.push(HeatmapMonthLabel {
                week_ix,
                month: first_of_month.date.month(),
                year: first_of_month.date.year(),
            });
        }
    }
    // Prepend start month on column 0 only if it does not collide with the next month label.
    if let Some(first_in_range) = weeks.first().and_then(|week| {
        week.iter()
            .find(|cell| cell.kind != HeatmapCellKind::OutOfRange)
    }) {
        let first_label_col = month_labels.first().map(|label| label.week_ix);
        if first_label_col.is_none_or(|col| col >= 3) {
            month_labels.insert(
                0,
                HeatmapMonthLabel {
                    week_ix: 0,
                    month: first_in_range.date.month(),
                    year: first_in_range.date.year(),
                },
            );
        }
    }

    HeatmapGrid {
        start_date: range_start,
        end_date: range_end,
        week_start,
        weeks,
        month_labels,
        thresholds,
    }
}

pub(super) fn date_and_hour_with_offset(ts: i64, offset_secs: i64) -> Option<(NaiveDate, u32)> {
    let dt = DateTime::from_timestamp(ts.saturating_add(offset_secs), 0)?;
    Some((dt.date_naive(), dt.hour()))
}
