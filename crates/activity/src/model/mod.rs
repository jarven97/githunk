mod aggregate;
pub use aggregate::*;
mod monthly_report;
pub use monthly_report::*;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{Days, NaiveDate, Weekday};
use githunk_core::{CommitLineStats, RepoActivityHeaderScan};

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
