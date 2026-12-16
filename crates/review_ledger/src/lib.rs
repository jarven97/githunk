pub mod markdown;
pub mod model;
#[cfg(not(target_family = "wasm"))]
pub mod store;

pub use markdown::{
    ReviewMarkdownInput, format_multi_repo_review_markdown, format_review_markdown,
    format_single_comment_markdown, suggested_multi_repo_review_markdown_filename,
    suggested_review_markdown_filename,
};
pub use model::{
    BranchReviewBookmark, RemoteReviewPlatform, ReviewAuthorRef, ReviewCategory, ReviewComment,
    ReviewDraft, ReviewIssueCounts, ReviewLedgerError, ReviewLedgerStore, ReviewQuery,
    ReviewRecord, ReviewRecordSource, ReviewSeverity, ReviewSource, ReviewStoreStats, ReviewTarget,
    ReviewVerdict, draft_key_for_commit, draft_key_for_range, new_ledger_id,
};
#[cfg(not(target_family = "wasm"))]
pub use store::{LocalReviewStore, default_reviews_dir};

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use chrono::{Local, TimeZone};

    use super::*;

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
                "githunk-review-ledger-{label}-{}-{ts}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sample_author(name: &str, email: &str) -> ReviewAuthorRef {
        ReviewAuthorRef {
            name: name.to_owned(),
            email: email.to_owned(),
        }
    }

    fn sample_record(id: &str, repo_id: &str, created_at: i64) -> ReviewRecord {
        ReviewRecord {
            id: id.to_owned(),
            source: ReviewSource::Local,
            repo_id: repo_id.to_owned(),
            submodule_path: None,
            target: ReviewTarget::CommitRange {
                base_oid: "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2".to_owned(),
                target_oid: "b8f12c90e5f6a1b2c3d4e5f6a1b2c3d4e5f6b8f1".to_owned(),
                branch_name: Some("feat-pay".to_owned()),
            },
            reviewer: sample_author("Jarven", "jarven@example.com"),
            reviewees: vec![sample_author("Alice", "alice@example.com")],
            verdict: ReviewVerdict::ChangesRequested,
            summary: "需要补齐幂等校验".to_owned(),
            comments: vec![
                ReviewComment {
                    id: "c1".to_owned(),
                    path: "crates/pay/src/checkout.rs".to_owned(),
                    side: Some("modified".to_owned()),
                    start_line: Some(42),
                    end_line: Some(48),
                    severity: ReviewSeverity::Blocker,
                    category: ReviewCategory::Bug,
                    body: "扣款重试路径未做幂等键校验。".to_owned(),
                    target_author: Some(sample_author("Alice", "alice@example.com")),
                    resolved: false,
                    created_at,
                },
                ReviewComment {
                    id: "c2".to_owned(),
                    path: "crates/pay/src/checkout.rs".to_owned(),
                    side: Some("modified".to_owned()),
                    start_line: Some(91),
                    end_line: Some(91),
                    severity: ReviewSeverity::Note,
                    category: ReviewCategory::General,
                    body: "这里命名很清晰。".to_owned(),
                    target_author: None,
                    resolved: false,
                    created_at: created_at + 1,
                },
            ],
            total_files: 3,
            covered_commits: 4,
            covered_insertions: 120,
            covered_deletions: 18,
            created_at,
            updated_at: created_at,
        }
    }

    #[test]
    fn saves_upserts_queries_across_monthly_shards_and_deletes_records() {
        let dir = TempDir::new("records");
        let store = LocalReviewStore::new(&dir.0);

        let nov_ts = Local
            .with_ymd_and_hms(2027, 1, 18, 15, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let oct_ts = Local
            .with_ymd_and_hms(2026, 12, 15, 10, 0, 0)
            .single()
            .unwrap()
            .timestamp();

        let mut rec_nov = sample_record("r-nov", "repo-githunk", nov_ts);
        let rec_oct = sample_record("r-oct", "repo-other", oct_ts);
        store.save_record(&rec_nov).unwrap();
        store.save_record(&rec_oct).unwrap();

        // Compact JSON: no pretty-printing newlines
        let raw_shard = std::fs::read_to_string(dir.0.join("records-2027-01.json")).unwrap();
        assert!(!raw_shard.contains('\n'));
        assert!(!raw_shard.contains("\"resolved\":false"));
        assert!(!raw_shard.contains("submodule_path"));

        // Upsert existing record in same shard
        rec_nov.summary = "updated".to_owned();
        store.save_record(&rec_nov).unwrap();

        let all = store.load_all_records().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, "r-nov");
        assert_eq!(all[0].summary, "updated");

        let counts = all[0].issue_counts();
        assert_eq!(counts.blockers, 1);
        assert_eq!(counts.notes, 1);
        assert_eq!(counts.total_issues(), 1);

        let mut repo_ids = HashSet::new();
        repo_ids.insert("repo-githunk".to_owned());
        let queried = store
            .query_records(&ReviewQuery {
                since_ts: Some(nov_ts - 3600),
                until_ts: Some(nov_ts + 3600),
                repo_ids: Some(repo_ids),
            })
            .unwrap();
        assert_eq!(queried.len(), 1);
        assert_eq!(queried[0].id, "r-nov");

        // find_latest_record_for_target distinguishes submodule_path
        let found = store
            .find_latest_record_for_target("repo-githunk", None, &rec_nov.target)
            .unwrap();
        assert_eq!(found.as_ref().map(|r| r.id.as_str()), Some("r-nov"));
        let found_sub = store
            .find_latest_record_for_target("repo-githunk", Some("crates/sub"), &rec_nov.target)
            .unwrap();
        assert!(found_sub.is_none());

        assert!(store.delete_record("r-oct", oct_ts).unwrap());
        assert!(!store.delete_record("r-oct", oct_ts).unwrap());
        assert_eq!(store.load_all_records().unwrap().len(), 1);
    }

    #[test]
    fn remote_and_local_sources_round_trip_through_json() {
        let remote = ReviewRecord {
            source: ReviewSource::Remote {
                provider: RemoteReviewPlatform::GitHub,
                external_id: "pr-42".to_owned(),
                web_url: Some("https://github.com/org/repo/pull/42".to_owned()),
            },
            submodule_path: Some("libs/core".to_owned()),
            target: ReviewTarget::PullRequest {
                number: 42,
                title: "Add activity view".to_owned(),
                head_oid: "1234567".to_owned(),
            },
            ..sample_record("r-remote", "repo-githunk", 1_700_000_000)
        };
        let json = serde_json::to_string(&remote).unwrap();
        let decoded: ReviewRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, remote);
    }

    #[test]
    fn skips_empty_and_default_fields_in_json() {
        let minimal = ReviewRecord {
            id: "r-min".to_owned(),
            source: ReviewSource::Local,
            repo_id: "repo-1".to_owned(),
            submodule_path: None,
            target: ReviewTarget::Commit {
                oid: "1234567".to_owned(),
            },
            reviewer: sample_author("Jarven", "j@example.com"),
            reviewees: Vec::new(),
            verdict: ReviewVerdict::Approved,
            summary: String::new(),
            comments: Vec::new(),
            total_files: 0,
            covered_commits: 0,
            covered_insertions: 0,
            covered_deletions: 0,
            created_at: 1_700_000_000,
            updated_at: 1_700_000_000,
        };
        let json = serde_json::to_string(&minimal).unwrap();
        for omitted in [
            "submodule_path",
            "reviewees",
            "summary",
            "comments",
            "total_files",
            "covered_commits",
            "covered_insertions",
            "covered_deletions",
        ] {
            assert!(
                !json.contains(omitted),
                "expected {omitted} to be omitted from {json}"
            );
        }
        let decoded: ReviewRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, minimal);
    }

    #[test]
    fn bookmarks_persist_and_remove_cleanly() {
        let dir = TempDir::new("bookmarks");
        let store = LocalReviewStore::new(&dir.0);
        let common_dir = PathBuf::from("/repos/githunk/.git");

        let bookmark = BranchReviewBookmark {
            repo_common_dir: common_dir.clone(),
            branch_ref: "refs/heads/feat-pay".to_owned(),
            last_reviewed_oid: "b8f12c90".to_owned(),
            base_branch: Some("main".to_owned()),
            last_review_id: "r1".to_owned(),
            updated_at: 200,
        };
        store.upsert_bookmark(bookmark.clone()).unwrap();
        assert_eq!(
            store
                .bookmark_for(&common_dir, "refs/heads/feat-pay")
                .unwrap(),
            Some(bookmark)
        );
        assert_eq!(store.stats().total_bookmarks, 1);

        assert!(
            store
                .remove_bookmark(&common_dir, "refs/heads/feat-pay")
                .unwrap()
        );
        assert_eq!(store.stats().total_bookmarks, 0);
    }

    #[test]
    fn formats_markdown_review_feedback_with_grouped_files_and_excerpts() {
        let ts = Local
            .with_ymd_and_hms(2026, 12, 16, 14, 5, 9)
            .single()
            .unwrap()
            .timestamp();
        let record = sample_record("r1", "repo-githunk", ts);
        let mut excerpts = HashMap::new();
        excerpts.insert(
            "c1".to_owned(),
            "let res = client.charge(order.id).await?;".to_owned(),
        );
        let md = format_review_markdown(&record, "GitHunk", &excerpts);
        assert!(md.contains("### Code Review 意见 — `GitHunk` (`feat-pay`: `a1b2c3d..b8f12c9`)"));
        assert!(md.contains("**需修改**（阻断 1 · 一般 0 · 建议 0 · 备注 1）"));
        assert!(md.contains("- 评审人：Jarven"));
        assert!(md.contains("- 作者：Alice"));
        assert!(md.contains("- 时间：2026-12-16 14:05:09"));
        assert!(md.contains("- 覆盖范围：3 文件 · 4 commits（+120 / -18）"));
        assert!(md.contains("#### `crates/pay/src/checkout.rs`"));
        assert!(md.contains("**[阻断][Bug] L42–L48**"));
        assert!(md.contains("```rust"));
        assert!(md.contains("**[备注][General] L91**"));
        assert!(!md.contains("（@Alice）"));

        let filename = suggested_review_markdown_filename(&record, "GitHunk");
        assert!(filename.starts_with("review-GitHunk-feat-pay-b8f12c9-"));
        assert!(filename.ends_with(".md"));
    }

    #[test]
    fn formats_excerpt_with_file_language_and_falls_back_without_excerpt() {
        let record = sample_record("r2", "repo-githunk", 1_700_000_000);
        let mut excerpts = HashMap::new();
        excerpts.insert(
            "c1".to_owned(),
            "let order = load();\nclient.charge_idempotent(order.id, key).await?;".to_owned(),
        );
        let md = format_review_markdown(&record, "githunk", &excerpts);
        assert!(md.contains("```rust"));
        assert!(!md.contains("```diff"));

        // Without excerpts, gracefully falls back to file path + line range only
        let md_no_excerpt = format_review_markdown(&record, "githunk", &HashMap::new());
        assert!(md_no_excerpt.contains("**[阻断][Bug] L42–L48**"));
        assert!(!md_no_excerpt.contains("```rust"));
    }

    #[test]
    fn strips_legacy_diff_prefixes_from_code_excerpt_in_markdown_preview() {
        let mut record = sample_record("r3", "repo-githunk", 1_700_000_000);
        let mut excerpts = HashMap::new();
        excerpts.insert(
            "c1".to_owned(),
            " fn pay() {\n-    charge();\n+    charge_idempotent(key);\n }".to_owned(),
        );
        let md = format_review_markdown(&record, "githunk", &excerpts);
        assert!(md.contains("   ```rust\n"));
        assert!(md.contains("   fn pay() {\n"));
        assert!(md.contains("       charge();\n"));
        assert!(md.contains("       charge_idempotent(key);\n"));
        assert!(md.contains("   }\n"));
        assert!(!md.contains("\n   -    charge();"));
        assert!(!md.contains("\n   +    charge_idempotent(key);"));

        // Preserves plain indented code without diff markers
        excerpts.insert("c1".to_owned(), "    let a = 1;\n    let b = 2;".to_owned());
        let indented_md = format_review_markdown(&record, "githunk", &excerpts);
        assert!(indented_md.contains("       let a = 1;\n       let b = 2;\n"));

        // Preserves markdown bullet lists in .md files
        record.comments[0].path = "README.md".to_owned();
        excerpts.insert("c1".to_owned(), "- item one\n- item two".to_owned());
        let markdown_md = format_review_markdown(&record, "githunk", &excerpts);
        assert!(markdown_md.contains("   - item one\n   - item two\n"));
    }

    #[test]
    fn corrupt_shard_refuses_overwrite_and_preserves_original_bytes() {
        let dir = TempDir::new("corrupt-shard");
        let store = LocalReviewStore::new(&dir.0);
        let ts = Local
            .with_ymd_and_hms(2027, 1, 18, 15, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let shard = dir.0.join("records-2027-01.json");
        let corrupt = "{not valid json";
        std::fs::write(&shard, corrupt).unwrap();

        let rec = sample_record("r-new", "repo-githunk", ts);
        assert!(matches!(
            store.save_record(&rec),
            Err(ReviewLedgerError::Json(_))
        ));
        assert_eq!(std::fs::read_to_string(&shard).unwrap(), corrupt);
    }

    #[test]
    fn concurrent_saves_preserve_all_records() {
        let dir = TempDir::new("concurrent-records");
        let store = LocalReviewStore::new(&dir.0);
        let ts = Local
            .with_ymd_and_hms(2027, 1, 18, 15, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        std::thread::scope(|scope| {
            for i in 0..8 {
                let store = store.clone();
                scope.spawn(move || {
                    let rec = sample_record(&format!("r-{i}"), "repo-githunk", ts);
                    store.save_record(&rec).unwrap();
                });
            }
        });
        assert_eq!(store.load_all_records().unwrap().len(), 8);
    }

    #[test]
    fn short_oid_handles_multibyte_utf8_without_panicking() {
        let mut record = sample_record("r-utf8", "repo-githunk", 1_700_000_000);
        record.target = ReviewTarget::CommitRange {
            base_oid: "一二三四五六七八".to_owned(),
            target_oid: "αβγδεζηθ".to_owned(),
            branch_name: None,
        };
        let md = format_review_markdown(&record, "githunk", &HashMap::new());
        assert!(md.contains("一二三四五六七"));
        assert!(md.contains("αβγδεζη"));
    }

    #[test]
    fn formats_single_comment_markdown_for_agent_context() {
        let record = sample_record("r-single", "repo-githunk", 1_700_000_000);
        let md = format_single_comment_markdown(
            "githunk",
            &record.target,
            &record.comments[0],
            Some("let res = client.charge(order.id).await?;"),
        );
        assert!(md.contains("- File: `crates/pay/src/checkout.rs`"));
        assert!(md.contains("- Context: `githunk` · `feat-pay` (`a1b2c3d..b8f12c9`)"));
        assert!(md.contains("- Location: L42–L48 (new)"));
        assert!(md.contains("- Tag: **[阻断][Bug]**"));
        assert!(md.contains("> 扣款重试路径未做幂等键校验。"));
        assert!(md.contains("```rust\nlet res = client.charge(order.id).await?;\n```"));

        let old_side_diff = ReviewComment {
            id: "c-old".to_owned(),
            path: "src/lib.rs".to_owned(),
            side: Some("original".to_owned()),
            start_line: Some(10),
            end_line: Some(10),
            severity: ReviewSeverity::Major,
            category: ReviewCategory::Security,
            body: "Avoid unwrap here".to_owned(),
            target_author: None,
            resolved: true,
            created_at: 1_700_000_000,
        };
        let md_old = format_single_comment_markdown(
            "githunk / sub",
            &ReviewTarget::Commit {
                oid: "1234567890abcdef".to_owned(),
            },
            &old_side_diff,
            Some("-let v = x.unwrap();\n+let v = x?;"),
        );
        assert!(md_old.contains("- Context: `githunk / sub` · `1234567`"));
        assert!(md_old.contains("- Location: L10 (old)"));
        assert!(md_old.contains("- Tag: **[一般][Security]** [已解决]"));
        assert!(md_old.contains("```diff\n-let v = x.unwrap();\n+let v = x?;\n```"));
    }

    #[test]
    fn formats_multi_repo_review_markdown_with_summary_and_sections() {
        let mut rec_a = sample_record("r1", "repo-fe", 1_700_000_000);
        rec_a.comments.clear();
        rec_a.verdict = ReviewVerdict::ChangesRequested;
        rec_a.summary = "Need API contract alignment".to_owned();
        rec_a.comments.push(ReviewComment {
            id: "c1".to_owned(),
            path: "src/api.ts".to_owned(),
            side: Some("modified".to_owned()),
            start_line: Some(12),
            end_line: Some(12),
            severity: ReviewSeverity::Blocker,
            category: ReviewCategory::Bug,
            body: "Mismatch field name".to_owned(),
            target_author: None,
            resolved: false,
            created_at: 1_700_000_000,
        });

        let mut rec_b = sample_record("r2", "repo-be", 1_700_000_100);
        rec_b.comments.clear();
        rec_b.verdict = ReviewVerdict::Approved;
        rec_b.comments.push(ReviewComment {
            id: "c2".to_owned(),
            path: "src/handler.rs".to_owned(),
            side: Some("modified".to_owned()),
            start_line: Some(45),
            end_line: Some(48),
            severity: ReviewSeverity::Suggestion,
            category: ReviewCategory::Design,
            body: "Extract helper".to_owned(),
            target_author: None,
            resolved: false,
            created_at: 1_700_000_100,
        });

        let empty_excerpts = HashMap::new();
        let inputs = [
            ReviewMarkdownInput {
                record: &rec_a,
                repo_display_name: "frontend",
                excerpts: &empty_excerpts,
            },
            ReviewMarkdownInput {
                record: &rec_b,
                repo_display_name: "backend",
                excerpts: &empty_excerpts,
            },
        ];
        let md = format_multi_repo_review_markdown(&inputs, Some("订单重构需求"));
        assert!(md.contains("# 订单重构需求"));
        assert!(md.contains("涉及仓库：**2 个** · 总计：阻断 1 · 一般 0 · 建议 1 · 备注 0"));
        assert!(md.contains("| `frontend` |"));
        assert!(md.contains("| `backend` |"));
        assert!(md.contains("### Code Review 意见 — `frontend`"));
        assert!(md.contains("### Code Review 意见 — `backend`"));
        assert!(md.contains("Mismatch field name"));
        assert!(md.contains("Extract helper"));

        let records = [rec_a, rec_b];
        let filename = suggested_multi_repo_review_markdown_filename(&records, None);
        assert!(filename.starts_with("review-multi-repo-2repos-"));
        assert!(filename.ends_with(".md"));
    }
}
