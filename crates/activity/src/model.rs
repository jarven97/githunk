use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Datelike, Days, Local, NaiveDate, Timelike, Weekday};
use githunk_git_types::{CommitLineStats, RepoActivityHeaderScan};
use githunk_pet::{PetActivityDay, PetActivitySummary};
use githunk_plugin_review_api::{ReviewRecord, ReviewSeverity, ReviewVerdict};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActivityDimension {
    #[default]
    AllRepositories,
    Repository,
    Author,
    MonthlyReport,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityTimeRange {
    #[default]
    Last12Months,
    Year(i32),
    Month {
        year: i32,
        month: u32,
    },
    Last90Days,
    Last30Days,
    Custom {
        start: NaiveDate,
        end: NaiveDate,
    },
}

impl ActivityTimeRange {
    pub fn resolve_bounds(self, today: NaiveDate) -> (NaiveDate, NaiveDate) {
        match self {
            Self::Last12Months => {
                let start = today.checked_sub_days(Days::new(364)).unwrap_or(today);
                (start, today)
            }
            Self::Year(year) => {
                let start = NaiveDate::from_ymd_opt(year, 1, 1).unwrap_or(today);
                let end = NaiveDate::from_ymd_opt(year, 12, 31).unwrap_or(today);
                (start, end)
            }
            Self::Month { year, month } => month_bounds(year, month).unwrap_or((today, today)),
            Self::Last90Days => {
                let start = today.checked_sub_days(Days::new(89)).unwrap_or(today);
                (start, today)
            }
            Self::Last30Days => {
                let start = today.checked_sub_days(Days::new(29)).unwrap_or(today);
                (start, today)
            }
            Self::Custom { start, end } => {
                if start <= end {
                    (start, end)
                } else {
                    (end, start)
                }
            }
        }
    }
}

pub fn month_bounds(year: i32, month: u32) -> Option<(NaiveDate, NaiveDate)> {
    let start = NaiveDate::from_ymd_opt(year, month, 1)?;
    let (next_y, next_m) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let next_start = NaiveDate::from_ymd_opt(next_y, next_m, 1)?;
    let end = next_start.pred_opt()?;
    Some((start, end))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityMetric {
    #[default]
    Commits,
    Lines,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityWeekStart {
    #[default]
    Sunday,
    Monday,
}

impl ActivityWeekStart {
    pub fn first_weekday(self) -> Weekday {
        match self {
            Self::Sunday => Weekday::Sun,
            Self::Monday => Weekday::Mon,
        }
    }

    pub fn last_weekday(self) -> Weekday {
        match self {
            Self::Sunday => Weekday::Sat,
            Self::Monday => Weekday::Sun,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityDateBasis {
    #[default]
    AuthorDate,
    CommitterDate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActivityLeaderboardSort {
    #[default]
    Commits,
    Insertions,
    TotalLines,
    ActiveDays,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorAliasGroupConfig {
    pub id: String,
    pub display_name: String,
    pub emails: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AliasEmailConflict {
    pub group_id: String,
    pub email: String,
    pub winning_group_id: String,
    pub winning_group_name: String,
}

pub fn parse_alias_emails(raw: &str) -> Vec<String> {
    let mut unique = Vec::new();
    for token in raw.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace()) {
        let normalized = token.trim().to_lowercase();
        if !normalized.is_empty() && !unique.contains(&normalized) {
            unique.push(normalized);
        }
    }
    unique
}

pub fn validate_alias_groups(groups: &[AuthorAliasGroupConfig]) -> Vec<AliasEmailConflict> {
    let mut claimed: HashMap<String, (String, String)> = HashMap::new();
    let mut conflicts = Vec::new();
    for group in groups {
        for raw_email in &group.emails {
            let email = raw_email.trim().to_lowercase();
            if email.is_empty() {
                continue;
            }
            if let Some((win_id, win_name)) = claimed.get(&email) {
                conflicts.push(AliasEmailConflict {
                    group_id: group.id.clone(),
                    email,
                    winning_group_id: win_id.clone(),
                    winning_group_name: win_name.clone(),
                });
            } else {
                claimed.insert(email, (group.id.clone(), group.display_name.clone()));
            }
        }
    }
    conflicts
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedAuthorKey {
    pub canonical_id: String,
    pub preferred_display_name: Option<String>,
    pub alias_group_id: Option<String>,
    pub is_me: bool,
}

#[derive(Clone, Debug, Default)]
pub struct AuthorIdentityResolver {
    email_to_group: HashMap<String, usize>,
    groups: Vec<AuthorAliasGroupConfig>,
    self_emails: HashSet<String>,
    self_group_ids: HashSet<String>,
}

impl AuthorIdentityResolver {
    pub fn new(alias_groups: &[AuthorAliasGroupConfig], self_emails: &HashSet<String>) -> Self {
        let normalized_self = self_emails
            .iter()
            .map(|email| email.trim().to_lowercase())
            .filter(|email| !email.is_empty())
            .collect::<HashSet<_>>();
        let mut email_to_group = HashMap::new();
        let mut groups = Vec::with_capacity(alias_groups.len());
        let mut self_group_ids = HashSet::new();

        for group in alias_groups {
            let idx = groups.len();
            let mut has_self = false;
            for raw_email in &group.emails {
                let email = raw_email.trim().to_lowercase();
                if email.is_empty() {
                    continue;
                }
                if !email_to_group.contains_key(&email) {
                    email_to_group.insert(email.clone(), idx);
                    if normalized_self.contains(&email) {
                        has_self = true;
                    }
                }
            }
            if has_self {
                self_group_ids.insert(group.id.clone());
            }
            groups.push(group.clone());
        }

        Self {
            email_to_group,
            groups,
            self_emails: normalized_self,
            self_group_ids,
        }
    }

    pub fn base_identity(name: &str, email: &str) -> String {
        let normalized_email = email.trim().to_lowercase();
        if normalized_email.is_empty() {
            format!("name:{}", name.trim().to_lowercase())
        } else {
            format!("email:{normalized_email}")
        }
    }

    pub fn resolve(&self, name: &str, email: &str) -> ResolvedAuthorKey {
        let normalized_email = email.trim().to_lowercase();
        if !normalized_email.is_empty()
            && let Some(&group_ix) = self.email_to_group.get(&normalized_email)
        {
            let group = &self.groups[group_ix];
            let display_name = (!group.display_name.trim().is_empty())
                .then(|| group.display_name.trim().to_owned());
            return ResolvedAuthorKey {
                canonical_id: format!("alias:{}", group.id),
                preferred_display_name: display_name,
                alias_group_id: Some(group.id.clone()),
                is_me: self.self_group_ids.contains(&group.id),
            };
        }

        let is_me = !normalized_email.is_empty() && self.self_emails.contains(&normalized_email);
        ResolvedAuthorKey {
            canonical_id: Self::base_identity(name, &normalized_email),
            preferred_display_name: None,
            alias_group_id: None,
            is_me,
        }
    }

    pub fn has_configured_self(&self) -> bool {
        !self.self_emails.is_empty() || !self.self_group_ids.is_empty()
    }

    pub fn me_canonical_ids(&self) -> HashSet<String> {
        let mut ids = HashSet::new();
        for email in &self.self_emails {
            if let Some(&group_ix) = self.email_to_group.get(email) {
                ids.insert(format!("alias:{}", self.groups[group_ix].id));
            } else {
                ids.insert(format!("email:{email}"));
            }
        }
        for group_id in &self.self_group_ids {
            ids.insert(format!("alias:{group_id}"));
        }
        ids
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HeatmapLevel {
    Zero,
    Low,
    Medium,
    High,
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeatmapCellKind {
    InRange,
    OutOfRange,
    Future,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeatmapCell {
    pub date: NaiveDate,
    pub kind: HeatmapCellKind,
    pub commit_count: u32,
    pub insertions: u64,
    pub deletions: u64,
    pub level: HeatmapLevel,
    pub top_breakdown: Vec<(String, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeatmapMonthLabel {
    pub week_ix: usize,
    pub month: u32,
    pub year: i32,
}

#[derive(Clone, Debug)]
pub struct HeatmapGrid {
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub week_start: ActivityWeekStart,
    pub weeks: Vec<[HeatmapCell; 7]>,
    pub month_labels: Vec<HeatmapMonthLabel>,
    pub thresholds: [u64; 3],
}

pub fn quantize_heatmap_level(
    value: u64,
    metric: ActivityMetric,
    non_zero_sorted: &[u64],
) -> (HeatmapLevel, [u64; 3]) {
    let thresholds = compute_thresholds(metric, non_zero_sorted);
    (level_for_thresholds(value, thresholds), thresholds)
}

fn level_for_thresholds(value: u64, thresholds: [u64; 3]) -> HeatmapLevel {
    if value == 0 {
        return HeatmapLevel::Zero;
    }
    if value <= thresholds[0] {
        HeatmapLevel::Low
    } else if value <= thresholds[1] {
        HeatmapLevel::Medium
    } else if value <= thresholds[2] {
        HeatmapLevel::High
    } else {
        HeatmapLevel::Max
    }
}

fn compute_thresholds(metric: ActivityMetric, non_zero_sorted: &[u64]) -> [u64; 3] {
    let Some(&max_val) = non_zero_sorted.last() else {
        return [1, 2, 3];
    };
    if metric == ActivityMetric::Commits && max_val <= 4 {
        return [1, 2, 3];
    }
    let q1 = percentile(non_zero_sorted, 25).max(1);
    let q2 = percentile(non_zero_sorted, 50).max(q1);
    let q3 = percentile(non_zero_sorted, 75).max(q2);
    [q1, q2, q3]
}

fn percentile(sorted: &[u64], pct: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() - 1) * pct) / 100;
    sorted[idx]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreakSummary {
    pub current_days: u32,
    pub current_includes_today: bool,
    pub longest_days: u32,
    pub longest_start: Option<NaiveDate>,
    pub longest_end: Option<NaiveDate>,
}

pub fn compute_streaks(
    active_dates: &BTreeSet<NaiveDate>,
    range_start: NaiveDate,
    range_end: NaiveDate,
    today: NaiveDate,
) -> StreakSummary {
    let effective_end = range_end.min(today);
    if effective_end < range_start {
        return StreakSummary::default();
    }

    let (current_days, current_includes_today) = if active_dates.contains(&effective_end) {
        (
            walk_streak_backwards(active_dates, effective_end, range_start),
            effective_end == today,
        )
    } else if effective_end == today
        && let Some(yesterday) = today.pred_opt()
        && yesterday >= range_start
        && active_dates.contains(&yesterday)
    {
        (
            walk_streak_backwards(active_dates, yesterday, range_start),
            false,
        )
    } else {
        (0, false)
    };

    let mut longest_days = 0_u32;
    let mut longest_start = None;
    let mut longest_end = None;
    let mut run_start: Option<NaiveDate> = None;
    let mut prev_date: Option<NaiveDate> = None;
    let mut run_len = 0_u32;

    for &date in active_dates.range(range_start..=effective_end) {
        if let Some(prev) = prev_date
            && prev.succ_opt() == Some(date)
        {
            run_len += 1;
        } else {
            run_start = Some(date);
            run_len = 1;
        }
        prev_date = Some(date);
        if run_len >= longest_days {
            longest_days = run_len;
            longest_start = run_start;
            longest_end = Some(date);
        }
    }

    StreakSummary {
        current_days,
        current_includes_today,
        longest_days,
        longest_start,
        longest_end,
    }
}

fn walk_streak_backwards(
    active_dates: &BTreeSet<NaiveDate>,
    mut cursor: NaiveDate,
    floor: NaiveDate,
) -> u32 {
    let mut count = 0_u32;
    while cursor >= floor && active_dates.contains(&cursor) {
        count += 1;
        let Some(prev) = cursor.pred_opt() else {
            break;
        };
        cursor = prev;
    }
    count
}

#[derive(Clone, Debug)]
pub struct RepoActivityInput<'a> {
    pub common_dir: &'a Path,
    pub work_dir: &'a Path,
    pub display_name: &'a str,
    pub scan: &'a RepoActivityHeaderScan,
    pub line_stats: &'a HashMap<[u8; 20], CommitLineStats>,
}

#[derive(Clone, Debug)]
pub struct ActivityFilter {
    pub dimension: ActivityDimension,
    pub time_range: ActivityTimeRange,
    pub metric: ActivityMetric,
    pub week_start: ActivityWeekStart,
    pub date_basis: ActivityDateBasis,
    pub include_merges: bool,
    pub selected_repos: Option<HashSet<PathBuf>>,
    pub selected_authors: Option<HashSet<String>>,
    pub selected_date: Option<NaiveDate>,
    pub today: NaiveDate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalAuthorInfo {
    pub canonical_id: String,
    pub display_name: String,
    pub emails: Vec<String>,
    pub commit_count: u64,
    pub is_me: bool,
    pub alias_group_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoRankItem {
    pub common_dir: PathBuf,
    pub work_dir: PathBuf,
    pub display_name: String,
    pub commit_count: u64,
    pub insertions: u64,
    pub deletions: u64,
    pub active_days: u32,
    pub latest_ts: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorRankItem {
    pub canonical_id: String,
    pub display_name: String,
    pub emails: Vec<String>,
    pub is_me: bool,
    pub alias_group_id: Option<String>,
    pub commit_count: u64,
    pub insertions: u64,
    pub deletions: u64,
    pub active_days: u32,
    pub latest_ts: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrendBucket {
    pub label: String,
    pub commits: u64,
    pub insertions: u64,
    pub deletions: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeekdayBucket {
    pub weekday_ix: usize, // 0 = Monday .. 6 = Sunday
    pub commits: u64,
    pub insertions: u64,
    pub deletions: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HourBucket {
    pub hour: u32,
    pub commits: u64,
    pub insertions: u64,
    pub deletions: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayCommitRef {
    pub repo_common_dir: Arc<Path>,
    pub repo_work_dir: Arc<Path>,
    pub repo_name: Arc<str>,
    pub oid: [u8; 20],
    pub author_id: Arc<str>,
    pub author_name: Arc<str>,
    pub timestamp: i64,
    pub insertions: u32,
    pub deletions: u32,
}

#[derive(Clone, Debug)]
pub struct AggregatedActivity {
    pub range_start: NaiveDate,
    pub range_end: NaiveDate,
    pub total_commits: u64,
    pub total_insertions: u64,
    pub total_deletions: u64,
    pub total_files_changed: u64,
    pub active_days: u32,
    pub elapsed_days: u32,
    pub streaks: StreakSummary,
    pub peak_day: Option<(NaiveDate, u32)>,
    pub heatmap: Arc<HeatmapGrid>,
    pub repo_ranks: Vec<RepoRankItem>,
    pub author_ranks: Vec<AuthorRankItem>,
    pub all_authors: Vec<CanonicalAuthorInfo>,
    pub available_years: Vec<i32>,
    pub trend_buckets: Vec<TrendBucket>,
    pub weekday_buckets: [WeekdayBucket; 7],
    pub hour_buckets: [HourBucket; 24],
    pub line_stats_complete: bool,
    pub line_stats_covered_commits: usize,
    pub line_stats_total_commits: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TrendKey {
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
struct DayAccumulator {
    commits: u32,
    insertions: u64,
    deletions: u64,
    /// Breakdown entity index (repo index or canonical author index) -> commit count
    breakdown_counts: HashMap<usize, u32>,
}

#[derive(Default)]
struct RepoRankAccum {
    commits: u64,
    insertions: u64,
    deletions: u64,
    active_dates: BTreeSet<NaiveDate>,
    last_date: Option<NaiveDate>,
    latest_ts: Option<i64>,
}

struct AuthorAccum {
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
struct TrendAccum {
    commits: u64,
    insertions: u64,
    deletions: u64,
}

#[derive(Clone, Copy)]
struct ResolvedAuthorSlot {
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

fn seed_trend_buckets(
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
fn build_heatmap_grid<'a>(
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

fn date_and_hour_with_offset(ts: i64, offset_secs: i64) -> Option<(NaiveDate, u32)> {
    let dt = DateTime::from_timestamp(ts.saturating_add(offset_secs), 0)?;
    Some((dt.date_naive(), dt.hour()))
}

#[derive(Clone, Debug)]
pub struct MonthlyReportFilter {
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub include_merges: bool,
    pub date_basis: ActivityDateBasis,
    pub large_commit_threshold: u64,
    pub selected_repos: Option<HashSet<PathBuf>>,
    pub selected_repo_ids: Option<HashSet<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyMemberRepoBreakdown {
    pub common_dir: PathBuf,
    pub work_dir: PathBuf,
    pub repo_name: String,
    pub commit_count: u64,
    pub insertions: u64,
    pub deletions: u64,
    pub files_changed: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyLargeCommitRef {
    pub repo_common_dir: PathBuf,
    pub repo_work_dir: PathBuf,
    pub repo_name: String,
    pub oid: [u8; 20],
    pub date: NaiveDate,
    pub insertions: u32,
    pub deletions: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonthlyReportRow {
    pub canonical_id: String,
    pub display_name: String,
    pub emails: Vec<String>,
    pub is_me: bool,
    pub commit_count: u64,
    pub insertions: u64,
    pub deletions: u64,
    pub files_changed: u64,
    pub active_days: u32,
    pub large_commit_count: u32,
    pub reviewed_count: u32,
    pub approved_count: u32,
    pub approval_rate: Option<f32>,
    pub blockers: u32,
    pub majors: u32,
    pub suggestions: u32,
    pub notes: u32,
    pub reviews_given_count: u32,
    pub reviews_given_files: u64,
    pub reviews_given_lines: u64,
    pub repo_breakdown: Vec<MonthlyMemberRepoBreakdown>,
    pub large_commits: Vec<MonthlyLargeCommitRef>,
    pub received_reviews: Vec<ReviewRecord>,
    pub given_reviews: Vec<ReviewRecord>,
    pub daily_commits: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonthlyReportSummary {
    pub member_count: usize,
    pub total_commits: u64,
    pub total_insertions: u64,
    pub total_deletions: u64,
    pub total_reviews: u32,
    pub total_blockers: u32,
    pub total_majors: u32,
    pub total_suggestions: u32,
    pub overall_approval_rate: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct MonthlyReport {
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub days_in_range: usize,
    pub summary: MonthlyReportSummary,
    pub rows: Vec<MonthlyReportRow>,
}

#[derive(Default)]
struct MonthlyMemberAccum {
    display_name: String,
    emails: BTreeSet<String>,
    is_me: bool,
    commit_count: u64,
    insertions: u64,
    deletions: u64,
    files_changed: u64,
    active_dates: BTreeSet<NaiveDate>,
    large_commit_count: u32,
    reviewed_count: u32,
    approved_count: u32,
    blockers: u32,
    majors: u32,
    suggestions: u32,
    notes: u32,
    reviews_given_count: u32,
    reviews_given_files: u64,
    reviews_given_lines: u64,
    repo_map: HashMap<PathBuf, MonthlyMemberRepoBreakdown>,
    large_commits: Vec<MonthlyLargeCommitRef>,
    received_reviews: Vec<ReviewRecord>,
    given_reviews: Vec<ReviewRecord>,
    daily_commits: Vec<u32>,
}

impl MonthlyMemberAccum {
    fn ensure_len(&mut self, days_in_range: usize) {
        if self.daily_commits.len() != days_in_range {
            self.daily_commits.resize(days_in_range, 0);
        }
    }
}

pub fn build_monthly_report(
    inputs: &[RepoActivityInput<'_>],
    review_records: &[ReviewRecord],
    resolver: &AuthorIdentityResolver,
    filter: &MonthlyReportFilter,
) -> MonthlyReport {
    let (range_start, range_end) = if filter.start_date <= filter.end_date {
        (filter.start_date, filter.end_date)
    } else {
        (filter.end_date, filter.start_date)
    };
    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());
    let days_in_range = (range_end - range_start).num_days().max(0) as usize + 1;
    let mut members: HashMap<String, MonthlyMemberAccum> = HashMap::new();

    for input in inputs {
        if let Some(selected) = &filter.selected_repos
            && !selected.contains(input.common_dir)
        {
            continue;
        }
        let resolved_authors = input
            .scan
            .authors
            .iter()
            .map(|raw| {
                let key = resolver.resolve(&raw.name, &raw.email);
                let display_name = key.preferred_display_name.clone().unwrap_or_else(|| {
                    if raw.name.trim().is_empty() {
                        raw.email.trim().to_owned()
                    } else {
                        raw.name.trim().to_owned()
                    }
                });
                (key, display_name, raw.email.trim().to_lowercase())
            })
            .collect::<Vec<_>>();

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
            if date < range_start || date > range_end {
                continue;
            }
            let Some((resolved, display_name, email)) =
                resolved_authors.get(commit.author_ix as usize)
            else {
                continue;
            };

            let member = members
                .entry(resolved.canonical_id.clone())
                .or_insert_with(|| MonthlyMemberAccum {
                    display_name: display_name.clone(),
                    is_me: resolved.is_me,
                    ..Default::default()
                });
            member.ensure_len(days_in_range);
            if !email.is_empty() {
                member.emails.insert(email.clone());
            }

            let stats = input
                .line_stats
                .get(&commit.oid)
                .copied()
                .unwrap_or_default();
            let ins = u64::from(stats.insertions);
            let del = u64::from(stats.deletions);
            let files = u64::from(stats.files_changed);

            member.commit_count += 1;
            member.insertions = member.insertions.saturating_add(ins);
            member.deletions = member.deletions.saturating_add(del);
            member.files_changed = member.files_changed.saturating_add(files);
            member.active_dates.insert(date);

            let day_ix = (date - range_start).num_days() as usize;
            if let Some(slot) = member.daily_commits.get_mut(day_ix) {
                *slot = slot.saturating_add(1);
            }

            if ins.saturating_add(del) > filter.large_commit_threshold {
                member.large_commit_count += 1;
                member.large_commits.push(MonthlyLargeCommitRef {
                    repo_common_dir: input.common_dir.to_path_buf(),
                    repo_work_dir: input.work_dir.to_path_buf(),
                    repo_name: input.display_name.to_owned(),
                    oid: commit.oid,
                    date,
                    insertions: stats.insertions,
                    deletions: stats.deletions,
                });
            }

            let repo_entry = member
                .repo_map
                .entry(input.common_dir.to_path_buf())
                .or_insert_with(|| MonthlyMemberRepoBreakdown {
                    common_dir: input.common_dir.to_path_buf(),
                    work_dir: input.work_dir.to_path_buf(),
                    repo_name: input.display_name.to_owned(),
                    commit_count: 0,
                    insertions: 0,
                    deletions: 0,
                    files_changed: 0,
                });
            repo_entry.commit_count += 1;
            repo_entry.insertions = repo_entry.insertions.saturating_add(ins);
            repo_entry.deletions = repo_entry.deletions.saturating_add(del);
            repo_entry.files_changed = repo_entry.files_changed.saturating_add(files);
        }
    }

    let mut total_reviews = 0_u32;
    let mut total_approved = 0_u32;
    let mut total_reviewee_slots = 0_u32;

    for record in review_records {
        if let Some(selected_ids) = &filter.selected_repo_ids
            && !selected_ids.contains(&record.repo_id)
        {
            continue;
        }
        let Some((date, _)) = date_and_hour_with_offset(record.created_at, local_offset_secs)
        else {
            continue;
        };
        if date < range_start || date > range_end {
            continue;
        }

        total_reviews += 1;
        let is_approved = record.verdict == ReviewVerdict::Approved;

        // Reviewees (deduplicated per record by canonical_id)
        let mut seen_reviewees = HashSet::new();
        for reviewee in &record.reviewees {
            let resolved = resolver.resolve(&reviewee.name, &reviewee.email);
            if !seen_reviewees.insert(resolved.canonical_id.clone()) {
                continue;
            }
            let display_name = resolved.preferred_display_name.unwrap_or_else(|| {
                if reviewee.name.trim().is_empty() {
                    reviewee.email.trim().to_owned()
                } else {
                    reviewee.name.trim().to_owned()
                }
            });
            let member =
                members
                    .entry(resolved.canonical_id)
                    .or_insert_with(|| MonthlyMemberAccum {
                        display_name,
                        is_me: resolved.is_me,
                        ..Default::default()
                    });
            member.ensure_len(days_in_range);
            let email = reviewee.email.trim().to_lowercase();
            if !email.is_empty() {
                member.emails.insert(email);
            }
            member.reviewed_count += 1;
            total_reviewee_slots += 1;
            if is_approved {
                member.approved_count += 1;
                total_approved += 1;
            }
            member.received_reviews.push(record.clone());
        }

        // Issues attributed to target_author (or single reviewee fallback)
        for comment in &record.comments {
            let target_ref = comment
                .target_author
                .as_ref()
                .or_else(|| (record.reviewees.len() == 1).then(|| &record.reviewees[0]));
            let Some(target) = target_ref else {
                continue;
            };
            let resolved = resolver.resolve(&target.name, &target.email);
            let display_name = resolved.preferred_display_name.unwrap_or_else(|| {
                if target.name.trim().is_empty() {
                    target.email.trim().to_owned()
                } else {
                    target.name.trim().to_owned()
                }
            });
            let member =
                members
                    .entry(resolved.canonical_id)
                    .or_insert_with(|| MonthlyMemberAccum {
                        display_name,
                        is_me: resolved.is_me,
                        ..Default::default()
                    });
            member.ensure_len(days_in_range);
            match comment.severity {
                ReviewSeverity::Blocker => member.blockers += 1,
                ReviewSeverity::Major => member.majors += 1,
                ReviewSeverity::Suggestion => member.suggestions += 1,
                ReviewSeverity::Note => member.notes += 1,
            }
        }

        // Reviewer credit
        let rev_resolved = resolver.resolve(&record.reviewer.name, &record.reviewer.email);
        let rev_display = rev_resolved.preferred_display_name.unwrap_or_else(|| {
            if record.reviewer.name.trim().is_empty() {
                record.reviewer.email.trim().to_owned()
            } else {
                record.reviewer.name.trim().to_owned()
            }
        });
        let reviewer_member =
            members
                .entry(rev_resolved.canonical_id)
                .or_insert_with(|| MonthlyMemberAccum {
                    display_name: rev_display,
                    is_me: rev_resolved.is_me,
                    ..Default::default()
                });
        reviewer_member.ensure_len(days_in_range);
        let rev_email = record.reviewer.email.trim().to_lowercase();
        if !rev_email.is_empty() {
            reviewer_member.emails.insert(rev_email);
        }
        reviewer_member.reviews_given_count += 1;
        reviewer_member.reviews_given_files = reviewer_member
            .reviews_given_files
            .saturating_add(u64::from(record.total_files));
        reviewer_member.reviews_given_lines = reviewer_member.reviews_given_lines.saturating_add(
            record
                .covered_insertions
                .saturating_add(record.covered_deletions),
        );
        reviewer_member.given_reviews.push(record.clone());
    }

    let mut summary = MonthlyReportSummary {
        member_count: members.len(),
        total_reviews,
        overall_approval_rate: (total_reviewee_slots > 0)
            .then(|| (total_approved as f32 / total_reviewee_slots as f32) * 100.0),
        ..Default::default()
    };

    let mut rows = members
        .into_iter()
        .map(|(canonical_id, mut acc)| {
            acc.ensure_len(days_in_range);
            let mut repo_breakdown = acc.repo_map.into_values().collect::<Vec<_>>();
            repo_breakdown.sort_by(|left, right| {
                right
                    .commit_count
                    .cmp(&left.commit_count)
                    .then_with(|| left.repo_name.cmp(&right.repo_name))
            });
            acc.large_commits.sort_by(|left, right| {
                right.date.cmp(&left.date).then_with(|| {
                    (right.insertions + right.deletions).cmp(&(left.insertions + left.deletions))
                })
            });
            acc.received_reviews
                .sort_by_key(|record| std::cmp::Reverse(record.created_at));
            acc.given_reviews
                .sort_by_key(|record| std::cmp::Reverse(record.created_at));

            summary.total_commits += acc.commit_count;
            summary.total_insertions = summary.total_insertions.saturating_add(acc.insertions);
            summary.total_deletions = summary.total_deletions.saturating_add(acc.deletions);
            summary.total_blockers += acc.blockers;
            summary.total_majors += acc.majors;
            summary.total_suggestions += acc.suggestions;

            MonthlyReportRow {
                canonical_id,
                display_name: acc.display_name,
                emails: acc.emails.into_iter().collect(),
                is_me: acc.is_me,
                commit_count: acc.commit_count,
                insertions: acc.insertions,
                deletions: acc.deletions,
                files_changed: acc.files_changed,
                active_days: acc.active_dates.len() as u32,
                large_commit_count: acc.large_commit_count,
                reviewed_count: acc.reviewed_count,
                approved_count: acc.approved_count,
                approval_rate: (acc.reviewed_count > 0)
                    .then(|| (acc.approved_count as f32 / acc.reviewed_count as f32) * 100.0),
                blockers: acc.blockers,
                majors: acc.majors,
                suggestions: acc.suggestions,
                notes: acc.notes,
                reviews_given_count: acc.reviews_given_count,
                reviews_given_files: acc.reviews_given_files,
                reviews_given_lines: acc.reviews_given_lines,
                repo_breakdown,
                large_commits: acc.large_commits,
                received_reviews: acc.received_reviews,
                given_reviews: acc.given_reviews,
                daily_commits: acc.daily_commits,
            }
        })
        .collect::<Vec<_>>();

    rows.sort_by(|left, right| {
        right
            .commit_count
            .cmp(&left.commit_count)
            .then_with(|| {
                (right.reviewed_count + right.reviews_given_count)
                    .cmp(&(left.reviewed_count + left.reviews_given_count))
            })
            .then_with(|| cmp_ignore_case(&left.display_name, &right.display_name))
    });

    MonthlyReport {
        start_date: range_start,
        end_date: range_end,
        days_in_range,
        summary,
        rows,
    }
}

/// Aggregates the authenticated user's non-merge commits across repositories
/// into a lightweight `PetActivitySummary` for the `githunk-pet` growth engine.
pub fn build_pet_activity_summary(
    inputs: &[RepoActivityInput<'_>],
    resolver: &AuthorIdentityResolver,
    date_basis: ActivityDateBasis,
    selected_repos: Option<&HashSet<PathBuf>>,
) -> PetActivitySummary {
    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());
    let mut day_map: BTreeMap<NaiveDate, PetActivityDay> = BTreeMap::new();
    let mut weekly_repos: HashMap<(i32, u32), HashSet<&Path>> = HashMap::new();
    let mut early_bird_commits: u32 = 0;
    let mut night_owl_commits: u32 = 0;

    for input in inputs {
        if let Some(selected) = selected_repos
            && !selected.contains(input.common_dir)
        {
            continue;
        }
        let author_is_me: Vec<bool> = input
            .scan
            .authors
            .iter()
            .map(|raw| resolver.resolve(&raw.name, &raw.email).is_me)
            .collect();
        let any_me = author_is_me.iter().any(|&v| v);

        for commit in &input.scan.commits {
            if commit.is_merge {
                continue;
            }
            if (any_me || resolver.has_configured_self())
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

            let (ins, del) = input
                .line_stats
                .get(&commit.oid)
                .map(|s| (u64::from(s.insertions), u64::from(s.deletions)))
                .unwrap_or((0, 0));

            day_map
                .entry(date)
                .and_modify(|d| {
                    d.commits = d.commits.saturating_add(1);
                    d.insertions = d.insertions.saturating_add(ins);
                    d.deletions = d.deletions.saturating_add(del);
                })
                .or_insert(PetActivityDay {
                    date,
                    commits: 1,
                    insertions: ins,
                    deletions: del,
                });

            if (hour == 6) || (hour == 7) || (hour == 8 && minute <= 30) {
                early_bird_commits = early_bird_commits.saturating_add(1);
            }
            if !(3..23).contains(&hour) {
                night_owl_commits = night_owl_commits.saturating_add(1);
            }

            let iso = date.iso_week();
            weekly_repos
                .entry((iso.year(), iso.week()))
                .or_default()
                .insert(input.common_dir);
        }
    }

    let max_weekly_repos = weekly_repos.values().map(HashSet::len).max().unwrap_or(0);

    PetActivitySummary {
        days: day_map.into_values().collect(),
        early_bird_commits,
        night_owl_commits,
        max_weekly_repos,
    }
}

pub(crate) fn cmp_ignore_case(left: &str, right: &str) -> std::cmp::Ordering {
    if left.is_ascii() && right.is_ascii() {
        return left
            .bytes()
            .map(|byte| byte.to_ascii_lowercase())
            .cmp(right.bytes().map(|byte| byte.to_ascii_lowercase()));
    }
    left.chars()
        .flat_map(char::to_lowercase)
        .cmp(right.chars().flat_map(char::to_lowercase))
}

#[cfg(test)]
mod tests {
    use super::cmp_ignore_case;
    use std::cmp::Ordering;

    #[test]
    fn cmp_ignore_case_matches_lowercase_ordering() {
        assert_eq!(cmp_ignore_case("Alice", "alice"), Ordering::Equal);
        assert_eq!(cmp_ignore_case("alice", "Bob"), Ordering::Less);
        assert_eq!(cmp_ignore_case("Zoe", "bob"), Ordering::Greater);
        assert_eq!(cmp_ignore_case("Ärger", "ärger"), Ordering::Equal);
        assert_eq!(cmp_ignore_case("张三", "李四"), "张三".cmp("李四"));
    }
}
