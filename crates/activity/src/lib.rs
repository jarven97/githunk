pub mod cache;
pub mod charts;
pub mod export;
pub mod heatmap;
pub mod model;
pub mod plugin;
pub mod scanner;
pub mod sidebar;
pub mod types;
pub mod view;

pub use plugin::{
    ACTIVITY_ALL_REPOS_VIEW_ID, ACTIVITY_AUTHOR_VIEW_ID, ActivityOpenCommand, ActivityPlugin,
    ActivityRefreshCommand,
};

rust_i18n::i18n!("locales", fallback = "en");

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

pub use model::{
    ActivityDateBasis, ActivityDimension, ActivityLeaderboardSort, ActivityMetric,
    ActivityTimeRange, ActivityWeekStart, AliasEmailConflict, AuthorAliasGroupConfig,
    AuthorIdentityResolver, MonthlyReport, MonthlyReportSummary, build_activity_summary_snapshot,
    parse_alias_emails, validate_alias_groups,
};
pub use sidebar::render_navigation_rail;
pub use types::{
    ActivityExtraCardRendererFn, ActivityHost, ActivityLabels, ActivityLaunchTarget,
    ActivityPreferences, ActivityRepoSnapshotInput, ActivitySummaryFn, AsyncActivityBackend,
    AsyncFormatReviewMarkdownFn, AsyncReviewStoreFn, BoxFuture, DEFAULT_REPORT_COLUMN_WIDTHS,
    EnabledNavDimensionsFn, REPORT_COLUMN_COUNT, REPORT_COLUMN_MAX_WIDTHS,
    REPORT_COLUMN_MIN_WIDTHS, format_bytes_human,
};
pub use view::ActivityView;

#[cfg(test)]
mod tests {
    struct LocaleTestGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    impl Drop for LocaleTestGuard {
        fn drop(&mut self) {
            rust_i18n::set_locale("en");
        }
    }

    fn lock_locale_for_test() -> LocaleTestGuard {
        static LOCALE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LocaleTestGuard(LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner()))
    }

    use std::collections::{BTreeSet, HashMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use chrono::{Datelike, Local, NaiveDate, TimeZone};
    use githunk_core::{
        ActivityCommitRecord, CommitLineStats, RawActivityAuthor, RepoActivityHeaderScan,
    };
    use githunk_plugin_review_api::{
        ReviewAuthorRef, ReviewCategory, ReviewComment, ReviewRecord, ReviewSeverity, ReviewSource,
        ReviewTarget, ReviewVerdict,
    };

    use super::cache::{
        ActivityMemoryCache, clear_line_stats_cache, line_stats_cache_summary,
        load_line_stats_cache, repo_cache_file_path, save_line_stats_cache,
    };
    use super::export::{format_monthly_report_csv_bytes, format_monthly_report_markdown};
    use super::model::{
        ActivityDateBasis, ActivityDimension, ActivityFilter, ActivityMetric, ActivityTimeRange,
        ActivityWeekStart, AuthorAliasGroupConfig, AuthorIdentityResolver, HeatmapCellKind,
        HeatmapLevel, MonthlyReportFilter, RepoActivityInput, aggregate_activity,
        build_activity_summary_snapshot, build_monthly_report, compute_streaks, parse_alias_emails,
        quantize_heatmap_level, validate_alias_groups,
    };

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "githunk-activity-crate-{label}-{}-{ts}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ts_at(year: i32, month: u32, day: u32, hour: u32) -> i64 {
        Local
            .with_ymd_and_hms(year, month, day, hour, 0, 0)
            .single()
            .unwrap()
            .timestamp()
    }

    fn oid(seed: u8) -> [u8; 20] {
        [seed; 20]
    }

    #[test]
    fn resolves_four_layer_author_identities_with_conflicts_and_self_absorption() {
        let groups = vec![
            AuthorAliasGroupConfig {
                id: "g1".to_owned(),
                display_name: "Jarven".to_owned(),
                emails: parse_alias_emails("Work@Corp.com; personal@dev.io, work@corp.com"),
            },
            AuthorAliasGroupConfig {
                id: "g2".to_owned(),
                display_name: "Duplicate".to_owned(),
                emails: vec!["personal@dev.io".to_owned()],
            },
        ];
        let conflicts = validate_alias_groups(&groups);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].winning_group_id, "g1");
        assert_eq!(conflicts[0].email, "personal@dev.io");

        // Self email is only work@corp.com, so personal@dev.io in g1 must also resolve as is_me=true
        let mut self_emails = HashSet::new();
        self_emails.insert("work@corp.com".to_owned());
        let resolver = AuthorIdentityResolver::new(&groups, &self_emails);

        let r1 = resolver.resolve("J", "PERSONAL@DEV.IO");
        assert_eq!(r1.canonical_id, "alias:g1");
        assert_eq!(r1.preferred_display_name.as_deref(), Some("Jarven"));
        assert!(r1.is_me);

        let r2 = resolver.resolve("Bob", "bob@example.com");
        assert_eq!(r2.canonical_id, "email:bob@example.com");
        assert!(!r2.is_me);

        assert!(resolver.me_canonical_ids().contains("alias:g1"));
    }

    #[test]
    fn builds_calendar_grids_for_leap_year_future_days_and_week_starts() {
        let today = NaiveDate::from_ymd_opt(2028, 3, 15).unwrap();
        let (s12, e12) = ActivityTimeRange::Last12Months.resolve_bounds(today);
        assert_eq!(e12, today);
        assert_eq!((e12 - s12).num_days(), 364);

        let resolver = AuthorIdentityResolver::default();
        let scan = RepoActivityHeaderScan {
            common_dir: PathBuf::from("/r/.git"),
            refs_fingerprint: 1,
            tip_oids: Vec::new(),
            authors: vec![RawActivityAuthor {
                name: Arc::from("Alice"),
                email: Arc::from("alice@example.com"),
            }],
            commits: vec![ActivityCommitRecord {
                oid: oid(1),
                author_ix: 0,
                authored_ts: ts_at(2028, 2, 29, 14),
                committed_ts: ts_at(2028, 2, 29, 14),
                is_merge: false,
            }],
        };
        let stats = HashMap::from([(
            oid(1),
            CommitLineStats {
                insertions: 10,
                deletions: 2,
                files_changed: 1,
            },
        )]);
        let input = RepoActivityInput {
            common_dir: Path::new("/r/.git"),
            work_dir: Path::new("/r"),
            display_name: "r",
            scan: &scan,
            line_stats: &stats,
        };

        let agg = aggregate_activity(
            &[input],
            &resolver,
            &ActivityFilter {
                dimension: ActivityDimension::AllRepositories,
                time_range: ActivityTimeRange::Year(2028),
                metric: ActivityMetric::Commits,
                week_start: ActivityWeekStart::Monday,
                date_basis: ActivityDateBasis::AuthorDate,
                include_merges: false,
                selected_repos: None,
                selected_authors: None,
                selected_date: None,
                today,
            },
        );
        assert_eq!(agg.total_commits, 1);
        assert_eq!(agg.total_insertions, 10);
        assert_eq!(agg.total_deletions, 2);
        // Monday start means every week[0] is Monday
        assert_eq!(agg.heatmap.weeks[0][0].date.weekday(), chrono::Weekday::Mon);
        // Days after 2028-03-15 inside 2028 must be marked Future
        let dec_31 = agg
            .heatmap
            .weeks
            .iter()
            .flatten()
            .find(|c| c.date == NaiveDate::from_ymd_opt(2028, 12, 31).unwrap())
            .unwrap();
        assert_eq!(dec_31.kind, HeatmapCellKind::Future);
        let leap = agg
            .heatmap
            .weeks
            .iter()
            .flatten()
            .find(|c| c.date == NaiveDate::from_ymd_opt(2028, 2, 29).unwrap())
            .unwrap();
        assert_eq!(leap.commit_count, 1);
    }

    #[test]
    fn computes_streaks_and_quantizes_levels() {
        let start = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        let end = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();

        let mut dates = BTreeSet::new();
        for d in [16, 17, 18, 19, 24, 25] {
            dates.insert(NaiveDate::from_ymd_opt(2026, 12, d).unwrap());
        }
        // Today (26) has 0 commits, yesterday (25) + 24 gives current streak of 2
        let s = compute_streaks(&dates, start, end, today);
        assert_eq!(s.current_days, 2);
        assert!(!s.current_includes_today);
        assert_eq!(s.longest_days, 4);

        // Low-frequency linear mapping when max <= 4
        assert_eq!(
            quantize_heatmap_level(3, ActivityMetric::Commits, &[1, 2, 3]).0,
            HeatmapLevel::High
        );
        // High-frequency quartile mapping resists outlier (200)
        let samples = vec![1, 2, 2, 3, 4, 5, 6, 8, 200];
        let (lvl_mid, _) = quantize_heatmap_level(4, ActivityMetric::Commits, &samples);
        assert_eq!(lvl_mid, HeatmapLevel::Medium);
        let (lvl_max, _) = quantize_heatmap_level(200, ActivityMetric::Commits, &samples);
        assert_eq!(lvl_max, HeatmapLevel::Max);
    }

    #[test]
    fn builds_monthly_report_with_commits_and_reviews_and_exports_markdown_and_csv() {
        let _locale_guard = lock_locale_for_test();
        super::set_locale("zh-CN");
        let groups = vec![AuthorAliasGroupConfig {
            id: "alice".to_owned(),
            display_name: "Alice".to_owned(),
            emails: vec!["alice@work.com".to_owned(), "alice@old.com".to_owned()],
        }];
        let resolver = AuthorIdentityResolver::new(&groups, &HashSet::new());

        let scan = RepoActivityHeaderScan {
            common_dir: PathBuf::from("/repos/app/.git"),
            refs_fingerprint: 42,
            tip_oids: Vec::new(),
            authors: vec![
                RawActivityAuthor {
                    name: Arc::from("Alice W"),
                    email: Arc::from("alice@work.com"),
                },
                RawActivityAuthor {
                    name: Arc::from("Alice Old"),
                    email: Arc::from("alice@old.com"),
                },
            ],
            commits: vec![
                ActivityCommitRecord {
                    oid: oid(10),
                    author_ix: 0,
                    authored_ts: ts_at(2026, 12, 12, 11),
                    committed_ts: ts_at(2026, 12, 12, 11),
                    is_merge: false,
                },
                ActivityCommitRecord {
                    oid: oid(11),
                    author_ix: 1,
                    authored_ts: ts_at(2026, 12, 13, 16),
                    committed_ts: ts_at(2026, 12, 13, 16),
                    is_merge: false,
                },
                ActivityCommitRecord {
                    oid: oid(12),
                    author_ix: 0,
                    authored_ts: ts_at(2026, 12, 13, 17),
                    committed_ts: ts_at(2026, 12, 13, 17),
                    is_merge: true, // excluded by default
                },
            ],
        };
        let stats = HashMap::from([
            (
                oid(10),
                CommitLineStats {
                    insertions: 450,
                    deletions: 120, // 570 > 500 -> large commit
                    files_changed: 4,
                },
            ),
            (
                oid(11),
                CommitLineStats {
                    insertions: 30,
                    deletions: 10,
                    files_changed: 1,
                },
            ),
        ]);
        let input = RepoActivityInput {
            common_dir: Path::new("/repos/app/.git"),
            work_dir: Path::new("/repos/app"),
            display_name: "app",
            scan: &scan,
            line_stats: &stats,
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
                extra_snippets: Vec::new(),
                severity: ReviewSeverity::Blocker,
                category: ReviewCategory::Bug,
                body: "Missing check, \"quoted\" line".to_owned(),
                target_author: None,
                resolved: false,
                created_at: ts_at(2026, 12, 13, 10),
            }],
            total_files: 3,
            covered_commits: 2,
            covered_insertions: 480,
            covered_deletions: 130,
            created_at: ts_at(2026, 12, 13, 10),
            updated_at: ts_at(2026, 12, 13, 10),
        };

        let report = build_monthly_report(
            &[input],
            &[review],
            &resolver,
            &MonthlyReportFilter {
                start_date: NaiveDate::from_ymd_opt(2026, 12, 12).unwrap(),
                end_date: NaiveDate::from_ymd_opt(2026, 12, 31).unwrap(),
                include_merges: false,
                date_basis: ActivityDateBasis::AuthorDate,
                large_commit_threshold: 500,
                selected_repos: None,
                selected_repo_ids: None,
            },
        );

        assert_eq!(report.summary.member_count, 2); // Alice (merged) + Bob (reviewer-only)
        assert_eq!(report.summary.total_commits, 2);
        assert_eq!(report.summary.total_reviews, 1);
        assert_eq!(report.summary.total_blockers, 1);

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
        assert_eq!(alice.blockers, 1);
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
        assert!(md.contains("# 产出与 Code Review 报表（2026-12-12 ~ 2026-12-31）"));
        assert!(md.contains("| Alice | 2 | +480 / -130 | 2 | 1 | 1 | 0% | 1 / 0 / 0 | 0 |"));
        assert!(md.contains("## 阻断 / 一般问题摘录"));
        assert!(md.contains("`src/lib.rs L12–L18`"));

        let csv = format_monthly_report_csv_bytes(&report);
        assert!(csv.starts_with(b"\xEF\xBB\xBF"));
        let csv_text = String::from_utf8(csv[3..].to_vec()).unwrap();
        assert!(csv_text.contains("alice@old.com; alice@work.com"));
        assert!(
            csv_text
                .contains("Alice,alice@old.com; alice@work.com,2,480,130,5,2,1,1,0.0,1,0,0,0,0")
        );
        let mut quoted_report = report.clone();
        quoted_report.rows[0].display_name = "Alice, \"Admin\"\nLine".to_owned();
        let quoted_csv =
            String::from_utf8(format_monthly_report_csv_bytes(&quoted_report)[3..].to_vec())
                .unwrap();
        assert!(quoted_csv.contains("\"Alice, \"\"Admin\"\"\nLine\""));

        let mut formula_report = report.clone();
        formula_report.rows[0].display_name = "=CMD|'/C calc'!A0".to_owned();
        formula_report.rows[0].emails = vec![" @SUM(A1),\"x\"".to_owned(), "+123".to_owned()];
        let formula_csv =
            String::from_utf8(format_monthly_report_csv_bytes(&formula_report)[3..].to_vec())
                .unwrap();
        assert!(formula_csv.contains("'=CMD|'/C calc'!A0"));
        assert!(formula_csv.contains("\"' @SUM(A1),\"\"x\"\"; +123\""));
    }

    #[test]
    fn activity_summary_snapshot_returns_zero_when_configured_self_has_no_commits() {
        let resolver = AuthorIdentityResolver::new(&[], &HashSet::from(["me@work.com".to_owned()]));
        let scan = RepoActivityHeaderScan {
            common_dir: PathBuf::from("/repos/other/.git"),
            refs_fingerprint: 1,
            tip_oids: Vec::new(),
            authors: vec![RawActivityAuthor {
                name: Arc::from("Other"),
                email: Arc::from("other@work.com"),
            }],
            commits: vec![ActivityCommitRecord {
                oid: oid(99),
                author_ix: 0,
                authored_ts: ts_at(2026, 12, 12, 10),
                committed_ts: ts_at(2026, 12, 12, 10),
                is_merge: false,
            }],
        };
        let stats = HashMap::from([(
            oid(99),
            CommitLineStats {
                insertions: 10,
                deletions: 2,
                files_changed: 1,
            },
        )]);
        let input = RepoActivityInput {
            common_dir: Path::new("/repos/other/.git"),
            work_dir: Path::new("/repos/other"),
            display_name: "other",
            scan: &scan,
            line_stats: &stats,
        };
        let summary = build_activity_summary_snapshot(
            &[input],
            &resolver,
            ActivityDateBasis::AuthorDate,
            None,
        );
        assert!(summary.days.is_empty());
        assert_eq!(summary.early_bird_commits, 0);
        assert_eq!(summary.night_owl_commits, 0);
    }

    #[test]
    fn binary_disk_cache_round_trips_recovers_from_corruption_and_clears() {
        let dir = TempDir::new("disk-cache");
        let common_dir = Path::new("/repos/sample/.git");
        let stats = HashMap::from([
            (
                oid(1),
                CommitLineStats {
                    insertions: 123,
                    deletions: 45,
                    files_changed: 3,
                },
            ),
            (
                oid(2),
                CommitLineStats {
                    insertions: 0,
                    deletions: 9,
                    files_changed: 1,
                },
            ),
        ]);

        save_line_stats_cache(&dir.0, common_dir, &stats).unwrap();
        let loaded = load_line_stats_cache(&dir.0, common_dir);
        assert_eq!(loaded, stats);

        let summary = line_stats_cache_summary(&dir.0);
        assert_eq!(summary.files, 1);
        assert_eq!(summary.commits, 2);

        let mem = ActivityMemoryCache::default();
        assert!(mem.line_stats_for(common_dir).is_none());

        // Corrupt the binary file and verify graceful fallback
        let bin_path = repo_cache_file_path(&dir.0, common_dir);
        std::fs::write(&bin_path, b"BAD_DATA").unwrap();
        assert!(load_line_stats_cache(&dir.0, common_dir).is_empty());

        assert_eq!(clear_line_stats_cache(&dir.0).unwrap(), 1);
        assert_eq!(line_stats_cache_summary(&dir.0).files, 0);
    }

    #[test]
    fn activity_locales_have_identical_keys_and_switch_locale() {
        let keys = |source: &str| {
            source
                .lines()
                .filter_map(|line| {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') || line.starts_with("_version:") {
                        return None;
                    }
                    line.split_once(':').map(|(key, _)| key.to_string())
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(
            keys(include_str!("../locales/en.yml")),
            keys(include_str!("../locales/zh-CN.yml"))
        );
        let _locale_guard = lock_locale_for_test();
        super::set_locale("zh-CN");
        assert_eq!(
            super::ActivityLabels::localized().tab_title.as_ref(),
            "活跃度"
        );
        let sample_report = super::MonthlyReport {
            start_date: chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            end_date: chrono::NaiveDate::from_ymd_opt(2026, 1, 31).unwrap(),
            days_in_range: 31,
            rows: Vec::new(),
            summary: super::MonthlyReportSummary::default(),
        };
        let md_zh = super::export::format_monthly_report_markdown(&sample_report, "All", |_| {
            "repo".to_owned()
        });
        assert!(md_zh.contains("产出与 Code Review 报表"));
        super::set_locale("en");
        assert_eq!(
            super::ActivityLabels::localized().tab_title.as_ref(),
            "Activity"
        );
        let md_en = super::export::format_monthly_report_markdown(&sample_report, "All", |_| {
            "repo".to_owned()
        });
        assert!(md_en.contains("Output & Code Review Report"));
    }
}
