pub mod cache;
pub mod charts;
pub mod heatmap;
pub mod model;
pub mod plugin;
pub mod preferences;
mod runtime;
pub mod scanner;
pub mod settings;
mod settings_view;
pub mod sidebar;
pub mod summary_cache;
pub mod types;
pub mod view;

pub use plugin::{
    ACTIVITY_ALL_REPOS_VIEW_ID, ACTIVITY_AUTHOR_VIEW_ID, ACTIVITY_HUB_NAV_RAIL_VIEW_ID,
    ACTIVITY_PLUGIN_ID, ActivityOpenCommand, ActivityPlugin, ActivityRefreshCommand,
};
pub use runtime::{
    ACTIVITY_VIEW_IDLE_TTL, ActivityControllerService, ActivityControllerServiceKey,
};

rust_i18n::i18n!("locales", fallback = "en");

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

pub use model::{
    ActivityDateBasis, ActivityDimension, ActivityLeaderboardSort, ActivityMetric,
    ActivityTimeRange, ActivityWeekStart, AliasEmailConflict, AuthorAliasGroupConfig,
    AuthorIdentityResolver, build_activity_summary_snapshot, parse_alias_emails,
    validate_alias_groups,
};
pub use sidebar::render_navigation_rail;
pub use types::{
    ActivityExtraCardsFn, ActivityHost, ActivityLabels, ActivityLaunchTarget,
    ActivityPreferences, ActivityRepoSnapshotInput, ActivitySummaryFn, AsyncActivityBackend,
    BoxFuture, DEFAULT_REPORT_COLUMN_WIDTHS, EnabledNavDimensionsFn, REPORT_COLUMN_COUNT,
    REPORT_COLUMN_MAX_WIDTHS, REPORT_COLUMN_MIN_WIDTHS, RenderActivityReportFn, format_bytes_human,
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
    use githunk_backend::{
        ActivityCommitRecord, CommitLineStats, RawActivityAuthor, RepoActivityHeaderScan,
    };

    use super::cache::{
        ActivityMemoryCache, clear_line_stats_cache, line_stats_cache_summary,
        load_line_stats_cache, repo_cache_file_path, save_line_stats_cache,
    };
    use super::model::{
        ActivityDateBasis, ActivityDimension, ActivityFilter, ActivityMetric, ActivityTimeRange,
        ActivityWeekStart, AuthorAliasGroupConfig, AuthorIdentityResolver, HeatmapCellKind,
        HeatmapLevel, RepoActivityInput, aggregate_activity, build_activity_summary_snapshot,
        compute_streaks, parse_alias_emails, quantize_heatmap_level, validate_alias_groups,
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
        super::set_locale("en");
        assert_eq!(
            super::ActivityLabels::localized().tab_title.as_ref(),
            "Activity"
        );
    }
}
