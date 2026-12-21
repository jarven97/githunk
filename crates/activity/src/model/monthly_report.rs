use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use githunk_plugin_api::{ActivityDaySummary, ActivitySummarySnapshot};
use githunk_plugin_review_api::{ReviewRecord, ReviewSeverity, ReviewVerdict};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::*;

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
pub(super) struct MonthlyMemberAccum {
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
