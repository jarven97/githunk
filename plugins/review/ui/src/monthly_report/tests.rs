use super::*;
use gpui_kit::{Render, VisualTestContext};

struct TestKpiStripView;

impl Render for TestKpiStripView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .w(px(900.0))
            .gap_3()
            .items_stretch()
            .child(kpi_card(
                "monthly-kpi-members",
                "Active Members".into(),
                "5".to_owned(),
                None,
                cx,
            ))
            .child(kpi_card(
                "monthly-kpi-output",
                "Team Code Output".into(),
                "120 commits".to_owned(),
                Some("+3200 / -800".to_owned()),
                cx,
            ))
            .child(kpi_card(
                "monthly-kpi-reviews",
                "Reviews Completed".into(),
                "18".to_owned(),
                Some("94%".to_owned()),
                cx,
            ))
            .child(kpi_card(
                "monthly-kpi-issues",
                "Review Issues".into(),
                "0B / 2M / 5S".to_owned(),
                None,
                cx,
            ))
    }
}

#[gpui_kit::test]
fn monthly_report_kpi_cards_stretch_to_equal_height(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.add_window(|_, _| TestKpiStripView);
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.refresh().unwrap();
    vcx.run_until_parked();

    let members = vcx
        .debug_bounds("monthly-kpi-members")
        .expect("members bounds");
    let output = vcx
        .debug_bounds("monthly-kpi-output")
        .expect("output bounds");
    let reviews = vcx
        .debug_bounds("monthly-kpi-reviews")
        .expect("reviews bounds");
    let issues = vcx
        .debug_bounds("monthly-kpi-issues")
        .expect("issues bounds");

    assert!(output.size.height > px(0.0));
    assert_eq!(members.size.height, output.size.height);
    assert_eq!(reviews.size.height, output.size.height);
    assert_eq!(issues.size.height, output.size.height);
}

#[test]
fn builds_monthly_report_with_commits_and_reviews_and_exports_markdown_and_csv() {
    use crate::merge_reviews_into_monthly_report;
    use chrono::{Local, TimeZone};
    use githunk_plugin_review_api::{
        ReviewAuthorRef, ReviewComment, ReviewRecord, ReviewSource, ReviewTarget, ReviewVerdict,
    };
    use githunk_shell_services::{
        ActivityMemberOutput, ActivityOutputReport, ActivityReportDate, ActivityResolvedAuthor,
    };

    let prev_locale = rust_i18n::locale().to_string();
    rust_i18n::set_locale("zh-CN");
    let ts = Local
        .with_ymd_and_hms(2026, 12, 13, 10, 0, 0)
        .single()
        .unwrap()
        .timestamp();

    let output = ActivityOutputReport {
        revision: 1,
        invalidation_nonce: 0,
        start_date: ActivityReportDate {
            year: 2026,
            month: 12,
            day: 12,
        },
        end_date: ActivityReportDate {
            year: 2026,
            month: 12,
            day: 31,
        },
        days_in_range: 20,
        selected_repo_work_dirs: None,
        members: vec![ActivityMemberOutput {
            canonical_id: "alias:alice".to_owned(),
            display_name: "Alice".to_owned(),
            emails: vec!["alice@old.com".to_owned(), "alice@work.com".to_owned()],
            is_me: false,
            commit_count: 2,
            insertions: 480,
            deletions: 130,
            files_changed: 5,
            active_days: 2,
            large_commit_count: 1,
            repo_breakdown: Vec::new(),
            large_commits: Vec::new(),
            daily_commits: vec![0; 20],
        }],
    };

    let review = ReviewRecord {
        id: "rev-1".to_owned(),
        source: ReviewSource::Local,
        repo_id: "repo-app".to_owned(),
        submodule_path: None,
        target: ReviewTarget::CommitRange {
            base_oid: "1111111".to_owned(),
            target_oid: "2222222".to_owned(),
            branch_name: Some("feat-a".to_owned()),
        },
        reviewer: ReviewAuthorRef {
            name: "Bob".to_owned(),
            email: "bob@work.com".to_owned(),
        },
        reviewees: vec![ReviewAuthorRef {
            name: "Alice Old".to_owned(),
            email: "alice@old.com".to_owned(),
        }],
        verdict: ReviewVerdict::ChangesRequested,
        summary: "fix bug".to_owned(),
        comments: vec![ReviewComment {
            id: "c1".to_owned(),
            path: "src/lib.rs".to_owned(),
            side: Some("modified".to_owned()),
            start_line: Some(12),
            end_line: Some(18),
            code_excerpt: None,
            body: "Missing check, \"quoted\" line".to_owned(),
            target_author: None,
            resolved: false,
            created_at: ts,
        }],
        total_files: 3,
        covered_commits: 2,
        covered_insertions: 480,
        covered_deletions: 130,
        created_at: ts,
        updated_at: ts,
    };

    let report = merge_reviews_into_monthly_report(&output, &[review], None, &|name, email| {
        if email == "alice@old.com" || email == "alice@work.com" {
            ActivityResolvedAuthor {
                canonical_id: "alias:alice".to_owned(),
                preferred_display_name: Some("Alice".to_owned()),
                is_me: false,
            }
        } else {
            ActivityResolvedAuthor {
                canonical_id: format!("email:{}", email.trim().to_lowercase()),
                preferred_display_name: Some(name.to_owned()),
                is_me: false,
            }
        }
    });

    assert_eq!(report.summary.member_count, 2);
    assert_eq!(report.summary.total_commits, 2);
    assert_eq!(report.summary.total_reviews, 1);
    assert_eq!(report.summary.total_comments, 1);
    assert_eq!(report.summary.total_unresolved, 1);

    let alice = report
        .rows
        .iter()
        .find(|r| r.canonical_id == "alias:alice")
        .unwrap();
    assert_eq!(alice.commit_count, 2);
    assert_eq!(alice.insertions, 480);
    assert_eq!(alice.deletions, 130);
    assert_eq!(alice.active_days, 2);
    assert_eq!(alice.large_commit_count, 1);
    assert_eq!(alice.reviewed_count, 1);
    assert_eq!(alice.comment_count, 1);
    assert_eq!(alice.unresolved_count, 1);
    assert_eq!(alice.approval_rate, Some(0.0));

    let bob = report
        .rows
        .iter()
        .find(|r| r.canonical_id == "email:bob@work.com")
        .unwrap();
    assert_eq!(bob.commit_count, 0);
    assert_eq!(bob.reviews_given_count, 1);
    assert_eq!(bob.reviews_given_lines, 610);

    let md = format_monthly_report_markdown(&report, "全部仓库", |_| "app".to_owned());
    assert!(md.contains("2026-12-12 ~ 2026-12-31"));
    assert!(md.contains("| Alice | 2 | +480 / -130 | 2 | 1 | 1 | 0% | 1 / 1 | 0 |"));
    assert!(md.contains("`src/lib.rs L12–L18`"));

    let csv = format_monthly_report_csv_bytes(&report);
    assert!(csv.starts_with(b"\xEF\xBB\xBF"));
    let csv_text = String::from_utf8(csv[3..].to_vec()).unwrap();
    assert!(csv_text.contains("alice@old.com; alice@work.com"));
    assert!(csv_text.contains("Alice,alice@old.com; alice@work.com,2,480,130,5,2,1,1,0.0,1,1,0"));
    let mut quoted_report = report.clone();
    quoted_report.rows[0].display_name = "Alice, \"Admin\"\nLine".to_owned();
    let quoted_csv =
        String::from_utf8(format_monthly_report_csv_bytes(&quoted_report)[3..].to_vec()).unwrap();
    assert!(quoted_csv.contains("\"Alice, \"\"Admin\"\"\nLine\""));

    let mut formula_report = report;
    formula_report.rows[0].display_name = "=CMD|'/C calc'!A0".to_owned();
    formula_report.rows[0].emails = vec![" @SUM(A1),\"x\"".to_owned(), "+123".to_owned()];
    let formula_csv =
        String::from_utf8(format_monthly_report_csv_bytes(&formula_report)[3..].to_vec()).unwrap();
    assert!(formula_csv.contains("'=CMD|'/C calc'!A0"));
    assert!(formula_csv.contains("\"' @SUM(A1),\"\"x\"\"; +123\""));
    rust_i18n::set_locale(&prev_locale);
}
