use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Local, NaiveDate};
use githunk_plugin_api::{ActivityOutputReport, ActivityReportDate, ActivityResolvedAuthor};
use githunk_plugin_review_ledger::{ReviewRecord, ReviewVerdict};

use crate::{
    MonthlyLargeCommitRef, MonthlyMemberRepoBreakdown, MonthlyReport, MonthlyReportRow,
    MonthlyReportSummary,
};

fn to_naive_date(date: ActivityReportDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(date.year, date.month, date.day)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(1970, 1, 1).expect("unix epoch"))
}

fn date_with_offset(ts: i64, offset_secs: i64) -> Option<NaiveDate> {
    DateTime::from_timestamp(ts.saturating_add(offset_secs), 0).map(|dt| dt.date_naive())
}

fn cmp_ignore_case(left: &str, right: &str) -> std::cmp::Ordering {
    left.to_lowercase()
        .cmp(&right.to_lowercase())
        .then_with(|| left.cmp(right))
}

#[derive(Default)]
struct MergedMemberAccum {
    display_name: String,
    emails: BTreeSet<String>,
    is_me: bool,
    commit_count: u64,
    insertions: u64,
    deletions: u64,
    files_changed: u64,
    active_days: u32,
    large_commit_count: u32,
    reviewed_count: u32,
    approved_count: u32,
    comment_count: u32,
    unresolved_count: u32,
    reviews_given_count: u32,
    reviews_given_files: u64,
    reviews_given_lines: u64,
    repo_breakdown: Vec<MonthlyMemberRepoBreakdown>,
    large_commits: Vec<MonthlyLargeCommitRef>,
    received_reviews: Vec<ReviewRecord>,
    given_reviews: Vec<ReviewRecord>,
    daily_commits: Vec<u32>,
}

impl MergedMemberAccum {
    fn ensure_len(&mut self, days_in_range: usize) {
        if self.daily_commits.len() != days_in_range {
            self.daily_commits.resize(days_in_range, 0);
        }
    }
}

/// Merges commit-only [`ActivityOutputReport`] rows with review ledger records
/// using the host-provided canonical author identity resolver.
pub fn merge_reviews_into_monthly_report(
    output: &ActivityOutputReport,
    review_records: &[ReviewRecord],
    selected_repo_ids: Option<&HashSet<String>>,
    resolve_author: &dyn Fn(&str, &str) -> ActivityResolvedAuthor,
) -> MonthlyReport {
    let range_start = to_naive_date(output.start_date);
    let range_end = to_naive_date(output.end_date);
    let days_in_range = output.days_in_range;
    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());

    let mut members: HashMap<String, MergedMemberAccum> =
        HashMap::with_capacity(output.members.len());

    for member in &output.members {
        let mut daily = member.daily_commits.clone();
        if daily.len() != days_in_range {
            daily.resize(days_in_range, 0);
        }
        members.insert(
            member.canonical_id.clone(),
            MergedMemberAccum {
                display_name: member.display_name.clone(),
                emails: member.emails.iter().cloned().collect(),
                is_me: member.is_me,
                commit_count: member.commit_count,
                insertions: member.insertions,
                deletions: member.deletions,
                files_changed: member.files_changed,
                active_days: member.active_days,
                large_commit_count: member.large_commit_count,
                repo_breakdown: member
                    .repo_breakdown
                    .iter()
                    .map(|r| MonthlyMemberRepoBreakdown {
                        common_dir: r.common_dir.clone(),
                        work_dir: r.work_dir.clone(),
                        repo_name: r.repo_name.clone(),
                        commit_count: r.commit_count,
                        insertions: r.insertions,
                        deletions: r.deletions,
                        files_changed: r.files_changed,
                    })
                    .collect(),
                large_commits: member
                    .large_commits
                    .iter()
                    .map(|c| MonthlyLargeCommitRef {
                        repo_common_dir: c.repo_common_dir.clone(),
                        repo_work_dir: c.repo_work_dir.clone(),
                        repo_name: c.repo_name.clone(),
                        oid: c.oid,
                        date: to_naive_date(c.date),
                        insertions: c.insertions,
                        deletions: c.deletions,
                    })
                    .collect(),
                daily_commits: daily,
                ..Default::default()
            },
        );
    }

    let mut total_reviews = 0_u32;
    let mut total_approved = 0_u32;
    let mut total_reviewee_slots = 0_u32;

    for record in review_records {
        if let Some(selected_ids) = selected_repo_ids
            && !selected_ids.contains(&record.repo_id)
        {
            continue;
        }
        let Some(date) = date_with_offset(record.created_at, local_offset_secs) else {
            continue;
        };
        if date < range_start || date > range_end {
            continue;
        }

        total_reviews += 1;
        let is_approved = record.verdict == ReviewVerdict::Approved;

        let mut seen_reviewees = HashSet::new();
        for reviewee in &record.reviewees {
            let resolved = resolve_author(&reviewee.name, &reviewee.email);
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
                    .or_insert_with(|| MergedMemberAccum {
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

        for comment in &record.comments {
            let target_ref = comment
                .target_author
                .as_ref()
                .or_else(|| (record.reviewees.len() == 1).then(|| &record.reviewees[0]));
            let Some(target) = target_ref else {
                continue;
            };
            let resolved = resolve_author(&target.name, &target.email);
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
                    .or_insert_with(|| MergedMemberAccum {
                        display_name,
                        is_me: resolved.is_me,
                        ..Default::default()
                    });
            member.ensure_len(days_in_range);
            member.comment_count += 1;
            if !comment.resolved {
                member.unresolved_count += 1;
            }
        }

        let rev_resolved = resolve_author(&record.reviewer.name, &record.reviewer.email);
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
                .or_insert_with(|| MergedMemberAccum {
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
            acc.received_reviews
                .sort_by_key(|record| std::cmp::Reverse(record.created_at));
            acc.given_reviews
                .sort_by_key(|record| std::cmp::Reverse(record.created_at));

            summary.total_commits += acc.commit_count;
            summary.total_insertions = summary.total_insertions.saturating_add(acc.insertions);
            summary.total_deletions = summary.total_deletions.saturating_add(acc.deletions);
            summary.total_comments += acc.comment_count;
            summary.total_unresolved += acc.unresolved_count;

            MonthlyReportRow {
                canonical_id,
                display_name: acc.display_name,
                emails: acc.emails.into_iter().collect(),
                is_me: acc.is_me,
                commit_count: acc.commit_count,
                insertions: acc.insertions,
                deletions: acc.deletions,
                files_changed: acc.files_changed,
                active_days: acc.active_days,
                large_commit_count: acc.large_commit_count,
                reviewed_count: acc.reviewed_count,
                approved_count: acc.approved_count,
                approval_rate: (acc.reviewed_count > 0)
                    .then(|| (acc.approved_count as f32 / acc.reviewed_count as f32) * 100.0),
                comment_count: acc.comment_count,
                unresolved_count: acc.unresolved_count,
                reviews_given_count: acc.reviews_given_count,
                reviews_given_files: acc.reviews_given_files,
                reviews_given_lines: acc.reviews_given_lines,
                repo_breakdown: acc.repo_breakdown,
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
