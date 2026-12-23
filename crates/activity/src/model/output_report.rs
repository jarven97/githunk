use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use githunk_plugin_api::{ActivityDaySummary, ActivitySummarySnapshot};
use githunk_shell_services::{
    ActivityLargeCommitRef, ActivityMemberOutput, ActivityMemberRepoOutput, ActivityOutputReport,
    ActivityReportDate,
};

use super::*;

#[derive(Clone, Debug)]
pub struct ActivityOutputFilter {
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub include_merges: bool,
    pub date_basis: ActivityDateBasis,
    pub large_commit_threshold: u64,
    pub selected_repos: Option<HashSet<PathBuf>>,
}

#[derive(Default)]
struct MemberOutputAccum {
    display_name: String,
    emails: BTreeSet<String>,
    is_me: bool,
    commit_count: u64,
    insertions: u64,
    deletions: u64,
    files_changed: u64,
    active_dates: BTreeSet<NaiveDate>,
    large_commit_count: u32,
    repo_map: HashMap<PathBuf, ActivityMemberRepoOutput>,
    large_commits: Vec<ActivityLargeCommitRef>,
    daily_commits: Vec<u32>,
}

impl MemberOutputAccum {
    fn ensure_len(&mut self, days_in_range: usize) {
        if self.daily_commits.len() != days_in_range {
            self.daily_commits.resize(days_in_range, 0);
        }
    }
}

pub(crate) fn to_report_date(date: NaiveDate) -> ActivityReportDate {
    ActivityReportDate {
        year: date.year(),
        month: date.month(),
        day: date.day(),
    }
}

pub fn build_activity_output_report(
    inputs: &[RepoActivityInput<'_>],
    resolver: &AuthorIdentityResolver,
    filter: &ActivityOutputFilter,
) -> ActivityOutputReport {
    let (range_start, range_end) = if filter.start_date <= filter.end_date {
        (filter.start_date, filter.end_date)
    } else {
        (filter.end_date, filter.start_date)
    };
    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());
    let days_in_range = (range_end - range_start).num_days().max(0) as usize + 1;
    let mut members: HashMap<String, MemberOutputAccum> = HashMap::new();
    let selected_repo_work_dirs = filter.selected_repos.as_ref().map(|selected| {
        inputs
            .iter()
            .filter(|input| selected.contains(input.common_dir))
            .map(|input| input.work_dir.to_path_buf())
            .collect::<Vec<_>>()
    });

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
                .or_insert_with(|| MemberOutputAccum {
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
                member.large_commits.push(ActivityLargeCommitRef {
                    repo_common_dir: input.common_dir.to_path_buf(),
                    repo_work_dir: input.work_dir.to_path_buf(),
                    repo_name: input.display_name.to_owned(),
                    oid: commit.oid,
                    date: to_report_date(date),
                    insertions: stats.insertions,
                    deletions: stats.deletions,
                });
            }

            let repo_entry = member
                .repo_map
                .entry(input.common_dir.to_path_buf())
                .or_insert_with(|| ActivityMemberRepoOutput {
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

    let mut member_outputs = members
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

            ActivityMemberOutput {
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
                repo_breakdown,
                large_commits: acc.large_commits,
                daily_commits: acc.daily_commits,
            }
        })
        .collect::<Vec<_>>();

    member_outputs.sort_by(|left, right| {
        right
            .commit_count
            .cmp(&left.commit_count)
            .then_with(|| cmp_ignore_case(&left.display_name, &right.display_name))
    });

    ActivityOutputReport {
        revision: 0,
        invalidation_nonce: 0,
        start_date: to_report_date(range_start),
        end_date: to_report_date(range_end),
        days_in_range,
        selected_repo_work_dirs,
        members: member_outputs,
    }
}

/// Aggregates the authenticated user's non-merge commits across repositories
/// into a lightweight `ActivitySummarySnapshot` for plugins.
pub fn build_activity_summary_snapshot(
    inputs: &[RepoActivityInput<'_>],
    resolver: &AuthorIdentityResolver,
    date_basis: ActivityDateBasis,
    selected_repos: Option<&HashSet<PathBuf>>,
) -> ActivitySummarySnapshot {
    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());
    let mut day_map: BTreeMap<NaiveDate, ActivityDaySummary> = BTreeMap::new();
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
                .or_insert(ActivityDaySummary {
                    year: date.year(),
                    month: date.month(),
                    day: date.day(),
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

    ActivitySummarySnapshot {
        days: day_map.into_values().collect(),
        early_bird_commits,
        night_owl_commits,
        max_weekly_repos,
    }
}
