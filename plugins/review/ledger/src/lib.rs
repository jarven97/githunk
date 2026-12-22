pub mod async_store;
#[cfg(not(target_family = "wasm"))]
pub mod local_async_store;
#[cfg(not(target_family = "wasm"))]
pub mod local_store;
pub mod markdown;
pub mod model;

pub use async_store::{
    AsyncReviewStore, MemoryAsyncReviewStore, SwappableAsyncReviewStore, map_review_ledger_error,
};
#[cfg(not(target_family = "wasm"))]
pub use local_async_store::LocalAsyncReviewStore;
#[cfg(not(target_family = "wasm"))]
pub use local_store::{LocalReviewStore, default_reviews_dir};
pub use markdown::{
    COMMENT_TEMPLATE_VARS, DEFAULT_CUSTOM_COMMENT_TEMPLATE, DEFAULT_CUSTOM_REPORT_TEMPLATE,
    MarkdownExportOptions, MarkdownLocale, MarkdownTemplatePreset, NamedMarkdownTemplate,
    REPORT_TEMPLATE_VARS, ReviewMarkdownInput, TemplateDiagnostic, TemplateDiagnosticKind,
    format_multi_repo_review_markdown, format_multi_repo_review_markdown_with_locale,
    format_multi_repo_review_markdown_with_options, format_review_markdown,
    format_review_markdown_with_locale, format_review_markdown_with_options,
    format_single_comment_markdown, format_single_comment_markdown_with_locale,
    format_single_comment_markdown_with_options, parse_named_templates, render_template,
    sample_preview_review_record, serialize_named_templates,
    suggested_multi_repo_review_markdown_filename, suggested_review_markdown_filename,
    validate_template,
};
pub use model::{
    BranchReviewBookmark, RemoteReviewPlatform, ReviewAuthorRef, ReviewCategory, ReviewCodeSnippet,
    ReviewComment, ReviewDraft, ReviewIssueCounts, ReviewLedgerError, ReviewLedgerStore,
    ReviewQuery, ReviewRecord, ReviewRecordSource, ReviewSeverity, ReviewSource, ReviewStoreStats,
    ReviewTarget, ReviewVerdict, draft_key_for_commit, draft_key_for_range, new_ledger_id,
};

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use chrono::{Local, TimeZone};

    use super::*;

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
                    code_excerpt: None,
                    extra_snippets: Vec::new(),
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
                    code_excerpt: None,
                    extra_snippets: Vec::new(),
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

        excerpts.insert("c1".to_owned(), "    let a = 1;\n    let b = 2;".to_owned());
        let indented_md = format_review_markdown(&record, "githunk", &excerpts);
        assert!(indented_md.contains("       let a = 1;\n       let b = 2;\n"));

        record.comments[0].path = "README.md".to_owned();
        excerpts.insert("c1".to_owned(), "- item one\n- item two".to_owned());
        let markdown_md = format_review_markdown(&record, "githunk", &excerpts);
        assert!(markdown_md.contains("   - item one\n   - item two\n"));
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
            code_excerpt: None,
            extra_snippets: Vec::new(),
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
            code_excerpt: None,
            extra_snippets: Vec::new(),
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
            code_excerpt: None,
            extra_snippets: Vec::new(),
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

    #[test]
    fn markdown_export_handles_backticks_and_pipes() {
        let mut rec = sample_record("r-esc", "repo|one", 1_700_000_000);
        rec.target = ReviewTarget::CommitRange {
            base_oid: "1111111".to_owned(),
            target_oid: "2222222".to_owned(),
            branch_name: Some("feat|branch\nline".to_owned()),
        };
        let comment = ReviewComment {
            id: "c-fence".to_owned(),
            path: "README.md".to_owned(),
            side: Some("modified".to_owned()),
            start_line: Some(1),
            end_line: Some(3),
            code_excerpt: None,
            extra_snippets: Vec::new(),
            severity: ReviewSeverity::Note,
            category: ReviewCategory::General,
            body: "Nested fence test".to_owned(),
            target_author: None,
            resolved: false,
            created_at: 1_700_000_000,
        };
        rec.comments = vec![comment.clone()];
        let md = format_single_comment_markdown(
            "repo|one",
            &rec.target,
            &comment,
            Some("```rust\nfn main() {}\n```"),
        );
        assert!(md.contains("````markdown"));
        assert!(md.contains("````\n"));

        let empty_excerpts = HashMap::new();
        let multi = format_multi_repo_review_markdown(
            &[ReviewMarkdownInput {
                record: &rec,
                repo_display_name: "repo|one",
                excerpts: &empty_excerpts,
            }],
            None,
        );
        assert!(multi.contains("| `repo\\|one` | `feat\\|branch line`"));
    }

    #[test]
    fn persisted_code_excerpt_exports_even_when_live_excerpts_map_is_empty() {
        let mut rec = sample_record("r-excerpt", "repo-deleted", 1_700_000_000);
        rec.comments = vec![ReviewComment {
            id: "c-saved".to_owned(),
            path: "src/pay.rs".to_owned(),
            side: Some("modified".to_owned()),
            start_line: Some(10),
            end_line: Some(12),
            code_excerpt: Some("fn charge(amount: u64) {\n    process(amount);\n}".to_owned()),
            extra_snippets: Vec::new(),
            severity: ReviewSeverity::Blocker,
            category: ReviewCategory::Bug,
            body: "Missing idempotency guard".to_owned(),
            target_author: None,
            resolved: false,
            created_at: 1_700_000_000,
        }];

        let serialized = serde_json::to_string(&rec).expect("serialize");
        let restored: ReviewRecord = serde_json::from_str(&serialized).expect("deserialize");
        assert_eq!(
            restored.comments[0].code_excerpt.as_deref(),
            Some("fn charge(amount: u64) {\n    process(amount);\n}")
        );

        let empty = HashMap::new();
        let full_md = format_review_markdown(&restored, "deleted-repo", &empty);
        assert!(full_md.contains("fn charge(amount: u64)"));
        assert!(full_md.contains("process(amount);"));

        let single_md = format_single_comment_markdown(
            "deleted-repo",
            &restored.target,
            &restored.comments[0],
            None,
        );
        assert!(single_md.contains("fn charge(amount: u64)"));
    }

    #[test]
    fn english_markdown_export_uses_english_labels() {
        let record = sample_record("r-en", "GitHunk", 1_700_000_000);
        let empty = HashMap::new();
        let md = format_review_markdown_with_locale(&record, "GitHunk", &empty, MarkdownLocale::En);
        assert!(md.contains("### Code Review Feedback — `GitHunk`"));
        assert!(md.contains(
            "- Verdict: **Changes Requested** (Blocker 1 · Major 0 · Suggestion 0 · Note 1)"
        ));
        assert!(md.contains("- Reviewer: Jarven"));
        assert!(md.contains("- Author: Alice"));
        assert!(md.contains("**[Blocker][Bug] L42–L48**"));

        let multi = format_multi_repo_review_markdown_with_locale(
            &[ReviewMarkdownInput {
                record: &record,
                repo_display_name: "GitHunk",
                excerpts: &empty,
            }],
            None,
            MarkdownLocale::En,
        );
        assert!(multi.contains("# Multi-Repo Code Review Summary"));
        assert!(
            multi.contains(
                "| Repository | Target | Verdict | Blocker | Major | Suggestion | Note |"
            )
        );
        assert_eq!(MarkdownLocale::from_locale("en-US"), MarkdownLocale::En);
        assert_eq!(MarkdownLocale::from_locale("zh-CN"), MarkdownLocale::ZhCn);
    }

    #[test]
    fn template_renderer_handles_vars_conditionals_and_nested_if() {
        let mut vars = HashMap::new();
        vars.insert("repo", "GitHunk".to_owned());
        vars.insert("summary", "Needs work".to_owned());
        vars.insert("empty", String::new());
        vars.insert("extra", "detail".to_owned());

        let tpl = "Repo: {{repo}}{{#if summary}} | {{summary}}{{#if extra}} ({{extra}}){{/if}}{{/if}}{{#if empty}} HIDDEN{{/if}}{{#if missing}} NOPE{{/if}}";
        assert_eq!(
            render_template(tpl, &vars),
            "Repo: GitHunk | Needs work (detail)"
        );
    }

    #[test]
    fn export_options_support_presets_filters_and_custom_templates() {
        let mut record = sample_record("r-tpl", "repo-githunk", 1_700_000_000);
        record.comments[1].resolved = true;
        let mut excerpts = HashMap::new();
        excerpts.insert("c1".to_owned(), "let x = charge();".to_owned());

        // Filter out resolved comments and code excerpts in Standard preset.
        let filtered = format_review_markdown_with_options(
            &record,
            "GitHunk",
            &excerpts,
            &MarkdownExportOptions {
                locale: MarkdownLocale::En,
                preset: MarkdownTemplatePreset::Standard,
                include_resolved: false,
                include_code_excerpts: false,
                ..MarkdownExportOptions::default()
            },
        );
        assert!(filtered.contains("扣款重试路径"));
        assert!(!filtered.contains("这里命名很清晰"));
        assert!(!filtered.contains("let x = charge();"));

        // Compact preset produces one-line bullets.
        let compact = format_review_markdown_with_options(
            &record,
            "GitHunk",
            &excerpts,
            &MarkdownExportOptions {
                locale: MarkdownLocale::En,
                preset: MarkdownTemplatePreset::Compact,
                include_resolved: false,
                include_code_excerpts: true,
                ..MarkdownExportOptions::default()
            },
        );
        assert!(compact.contains("**`GitHunk`**"));
        assert!(compact.contains("- [Blocker][Bug] `crates/pay/src/checkout.rs:L42–L48`:"));
        assert!(compact.contains("let x = charge();"));

        // AI Agent preset produces structured XML tags.
        let agent = format_review_markdown_with_options(
            &record,
            "GitHunk",
            &excerpts,
            &MarkdownExportOptions {
                locale: MarkdownLocale::En,
                preset: MarkdownTemplatePreset::AiAgent,
                include_resolved: true,
                include_code_excerpts: true,
                ..MarkdownExportOptions::default()
            },
        );
        assert!(agent.contains("<code_review repo=\"GitHunk\""));
        assert!(agent.contains("<comment file=\"crates/pay/src/checkout.rs\""));
        assert!(agent.contains("resolved=\"true\""));
        assert!(agent.contains("</code_review>"));

        // Custom preset renders report and comment templates.
        let custom = format_review_markdown_with_options(
            &record,
            "GitHunk",
            &excerpts,
            &MarkdownExportOptions {
                locale: MarkdownLocale::En,
                preset: MarkdownTemplatePreset::Custom,
                include_resolved: false,
                include_code_excerpts: false,
                custom_report_template: Some(
                    "REPORT {{repo}} ({{comment_count}})\n{{comments}}".to_owned(),
                ),
                custom_comment_template: Some(
                    "#{{index}} {{file}} {{severity}} {{body}}\n".to_owned(),
                ),
            },
        );
        assert!(custom.starts_with("REPORT GitHunk (1)\n"));
        assert!(
            custom.contains("#1 crates/pay/src/checkout.rs Blocker 扣款重试路径未做幂等键校验。")
        );

        // Single comment respects Custom preset.
        let single_custom = format_single_comment_markdown_with_options(
            "GitHunk",
            &record.target,
            &record.comments[0],
            Some("let x = charge();"),
            &MarkdownExportOptions {
                locale: MarkdownLocale::En,
                preset: MarkdownTemplatePreset::Custom,
                include_code_excerpts: false,
                custom_comment_template: Some(
                    "{{file}}@{{location}}: {{body}}{{#if code_block}} CODE{{/if}}".to_owned(),
                ),
                ..MarkdownExportOptions::default()
            },
        );
        assert_eq!(
            single_custom,
            "crates/pay/src/checkout.rs@L42–L48 (new): 扣款重试路径未做幂等键校验。"
        );
    }

    #[test]
    fn multi_snippet_comment_renders_all_locations_and_code_blocks_across_presets() {
        let mut record = sample_record("rev-multi", "repo-1", 1_700_000_000);
        record.comments[0].extra_snippets.push(ReviewCodeSnippet {
            path: "crates/pay/src/retry.rs".to_owned(),
            side: Some("modified".to_owned()),
            start_line: Some(10),
            end_line: Some(15),
            code_excerpt: Some("pub fn retry_charge(id: &str) {\n    send(id);\n}".to_owned()),
        });
        let excerpts = HashMap::from([(
            record.comments[0].id.clone(),
            "pub fn charge(req: Request) {\n    retry_charge(&req.id);\n}".to_owned(),
        )]);

        let standard = format_review_markdown_with_options(
            &record,
            "GitHunk",
            &excerpts,
            &MarkdownExportOptions {
                locale: MarkdownLocale::ZhCn,
                preset: MarkdownTemplatePreset::Standard,
                include_resolved: false,
                include_code_excerpts: true,
                ..MarkdownExportOptions::default()
            },
        );
        assert!(standard.contains("crates/pay/src/checkout.rs:L42–L48"));
        assert!(standard.contains("crates/pay/src/retry.rs:L10–L15"));
        assert!(standard.contains("pub fn charge(req: Request)"));
        assert!(standard.contains("pub fn retry_charge(id: &str)"));

        let compact = format_review_markdown_with_options(
            &record,
            "GitHunk",
            &excerpts,
            &MarkdownExportOptions {
                locale: MarkdownLocale::En,
                preset: MarkdownTemplatePreset::Compact,
                include_resolved: false,
                include_code_excerpts: false,
                ..MarkdownExportOptions::default()
            },
        );
        assert!(compact.contains("`crates/pay/src/checkout.rs:L42–L48`"));
        assert!(compact.contains("`crates/pay/src/retry.rs:L10–L15`"));

        let agent = format_review_markdown_with_options(
            &record,
            "GitHunk",
            &excerpts,
            &MarkdownExportOptions {
                locale: MarkdownLocale::En,
                preset: MarkdownTemplatePreset::AiAgent,
                include_resolved: false,
                include_code_excerpts: true,
                ..MarkdownExportOptions::default()
            },
        );
        assert!(agent.contains(
            "locations=\"crates/pay/src/checkout.rs:L42–L48, crates/pay/src/retry.rs:L10–L15\""
        ));
        assert!(agent.contains("pub fn retry_charge(id: &str)"));

        let custom = format_review_markdown_with_options(
            &record,
            "GitHunk",
            &excerpts,
            &MarkdownExportOptions {
                locale: MarkdownLocale::En,
                preset: MarkdownTemplatePreset::Custom,
                include_resolved: false,
                include_code_excerpts: true,
                custom_report_template: Some("{{comments}}".to_owned()),
                custom_comment_template: Some(
                    "[{{snippet_count}}] {{locations}}\n{{code_block}}".to_owned(),
                ),
            },
        );
        assert!(
            custom.contains(
                "[2] crates/pay/src/checkout.rs:L42–L48, crates/pay/src/retry.rs:L10–L15"
            )
        );
        assert!(custom.contains("pub fn charge(req: Request)"));
        assert!(custom.contains("pub fn retry_charge(id: &str)"));
    }
}
