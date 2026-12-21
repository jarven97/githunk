use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::model::{
    ReviewAuthorRef, ReviewCategory, ReviewCodeSnippet, ReviewComment, ReviewRecord,
    ReviewSeverity, ReviewSource, ReviewTarget, ReviewVerdict,
};

use super::{
    DEFAULT_CUSTOM_COMMENT_TEMPLATE, DEFAULT_CUSTOM_REPORT_TEMPLATE, MarkdownLocale,
};

/// A user-saved custom Markdown export template pair (report + per-comment).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedMarkdownTemplate {
    pub id: String,
    pub name: String,
    pub report_template: String,
    pub comment_template: String,
}

impl NamedMarkdownTemplate {
    pub fn new_default(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            report_template: DEFAULT_CUSTOM_REPORT_TEMPLATE.to_owned(),
            comment_template: DEFAULT_CUSTOM_COMMENT_TEMPLATE.to_owned(),
        }
    }
}

/// Known variable tokens for report-level custom templates.
pub const REPORT_TEMPLATE_VARS: &[(&str, &str)] = &[
    ("repo", "{{repo}}"),
    ("target", "{{target}}"),
    ("verdict", "{{verdict}}"),
    ("comment_count", "{{comment_count}}"),
    ("blockers", "{{blockers}}"),
    ("majors", "{{majors}}"),
    ("suggestions", "{{suggestions}}"),
    ("notes", "{{notes}}"),
    ("reviewer", "{{reviewer}}"),
    ("authors", "{{authors}}"),
    ("time", "{{time}}"),
    ("coverage", "{{coverage}}"),
    ("summary", "{{summary}}"),
    ("comments", "{{comments}}"),
    ("#if summary", "{{#if summary}}\n{{summary}}\n{{/if}}"),
];

/// Known variable tokens for per-comment custom templates.
pub const COMMENT_TEMPLATE_VARS: &[(&str, &str)] = &[
    ("index", "{{index}}"),
    ("repo", "{{repo}}"),
    ("target", "{{target}}"),
    ("file", "{{file}}"),
    ("location", "{{location}}"),
    ("locations", "{{locations}}"),
    ("snippet_count", "{{snippet_count}}"),
    ("lines", "{{lines}}"),
    ("side", "{{side}}"),
    ("severity", "{{severity}}"),
    ("category", "{{category}}"),
    ("resolved", "{{resolved}}"),
    ("body", "{{body}}"),
    ("body_quoted", "{{body_quoted}}"),
    ("excerpt", "{{excerpt}}"),
    ("code_block", "{{code_block}}"),
    ("#if code_block", "{{#if code_block}}\n{{code_block}}\n{{/if}}"),
];

const KNOWN_REPORT_VAR_NAMES: &[&str] = &[
    "repo",
    "target",
    "verdict",
    "blockers",
    "majors",
    "suggestions",
    "notes",
    "reviewer",
    "authors",
    "time",
    "coverage",
    "summary",
    "comments",
    "comment_count",
];

const KNOWN_COMMENT_VAR_NAMES: &[&str] = &[
    "index",
    "repo",
    "target",
    "file",
    "location",
    "locations",
    "snippet_count",
    "lines",
    "side",
    "severity",
    "category",
    "resolved",
    "body",
    "body_quoted",
    "excerpt",
    "code_block",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateDiagnosticKind {
    UnclosedIf { count: usize },
    StrayEndIf,
    UnknownVariable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateDiagnostic {
    pub kind: TemplateDiagnosticKind,
}

impl TemplateDiagnostic {
    pub fn message(&self, locale: MarkdownLocale) -> String {
        match (&self.kind, locale.is_zh()) {
            (TemplateDiagnosticKind::UnclosedIf { count }, true) => {
                format!("存在 {count} 个未闭合的 {{{{#if ...}}}} 块")
            }
            (TemplateDiagnosticKind::UnclosedIf { count }, false) => {
                format!("{count} unclosed {{{{#if ...}}}} block(s)")
            }
            (TemplateDiagnosticKind::StrayEndIf, true) => {
                "存在多余的 {{/if}}（缺少对应的 {{#if ...}}）".to_owned()
            }
            (TemplateDiagnosticKind::StrayEndIf, false) => {
                "Unexpected {{/if}} without matching {{#if ...}}".to_owned()
            }
            (TemplateDiagnosticKind::UnknownVariable(name), true) => {
                format!("未知变量: {{{{{name}}}}}")
            }
            (TemplateDiagnosticKind::UnknownVariable(name), false) => {
                format!("Unknown variable: {{{{{name}}}}}")
            }
        }
    }
}

/// Validates mustache-like template syntax (`{{#if var}}`, `{{/if}}`, `{{var}}`)
/// and reports unclosed conditionals, stray closing tags, and unknown variables.
pub fn validate_template(template: &str, is_comment: bool) -> Vec<TemplateDiagnostic> {
    let known = if is_comment {
        KNOWN_COMMENT_VAR_NAMES
    } else {
        KNOWN_REPORT_VAR_NAMES
    };
    let mut diagnostics = Vec::new();
    let mut seen_unknown: Vec<String> = Vec::new();
    let mut if_depth: usize = 0;
    let mut rest = template;

    while let Some(open) = rest.find("{{") {
        let after_open = &rest[open + 2..];
        let Some(close) = after_open.find("}}") else {
            break;
        };
        let token = after_open[..close].trim();
        if let Some(cond) = token.strip_prefix("#if ") {
            if_depth += 1;
            let var = cond.trim();
            if !var.is_empty()
                && !known.contains(&var)
                && !seen_unknown.iter().any(|v| v == var)
            {
                seen_unknown.push(var.to_owned());
                diagnostics.push(TemplateDiagnostic {
                    kind: TemplateDiagnosticKind::UnknownVariable(var.to_owned()),
                });
            }
        } else if token == "/if" {
            if if_depth == 0 {
                diagnostics.push(TemplateDiagnostic {
                    kind: TemplateDiagnosticKind::StrayEndIf,
                });
            } else {
                if_depth -= 1;
            }
        } else if !token.is_empty()
            && !known.contains(&token)
            && !seen_unknown.iter().any(|v| v == token)
        {
            seen_unknown.push(token.to_owned());
            diagnostics.push(TemplateDiagnostic {
                kind: TemplateDiagnosticKind::UnknownVariable(token.to_owned()),
            });
        }
        rest = &after_open[close + 2..];
    }

    if if_depth > 0 {
        diagnostics.push(TemplateDiagnostic {
            kind: TemplateDiagnosticKind::UnclosedIf { count: if_depth },
        });
    }

    diagnostics
}

/// Parses persisted named templates from a plugin settings JSON value.
pub fn parse_named_templates(value: Option<&serde_json::Value>) -> Vec<NamedMarkdownTemplate> {
    let Some(value) = value else {
        return Vec::new();
    };
    if let Some(raw) = value.as_str() {
        return serde_json::from_str(raw).unwrap_or_default();
    }
    serde_json::from_value(value.clone()).unwrap_or_default()
}

/// Serializes named templates into a plugin settings JSON value.
pub fn serialize_named_templates(templates: &[NamedMarkdownTemplate]) -> serde_json::Value {
    serde_json::to_value(templates).unwrap_or_else(|_| serde_json::Value::Array(Vec::new()))
}

/// Builds a realistic sample [`ReviewRecord`] (including a multi-snippet Blocker
/// comment and a resolved Suggestion comment) for live template previewing.
pub fn sample_preview_review_record(
    locale: MarkdownLocale,
) -> (ReviewRecord, HashMap<String, String>) {
    let (summary, body_blocker, body_suggestion) = if locale.is_zh() {
        (
            "整体逻辑清晰，但扣款重试路径存在幂等性风险，建议修复后再合并。",
            "扣款入口与重试函数均未校验幂等键，网络抖动时可能触发重复扣款。",
            "建议提取公共错误映射辅助函数以减少重复分支。",
        )
    } else {
        (
            "Overall structure is clean, but the retry path lacks idempotency checks and needs a fix before merging.",
            "Both the charge entry point and retry helper skip idempotency-key validation, risking duplicate charges on network timeouts.",
            "Consider extracting a shared error-mapping helper to reduce duplicated branches.",
        )
    };

    let c1_id = "sample-comment-1".to_owned();
    let c2_id = "sample-comment-2".to_owned();
    let record = ReviewRecord {
        id: "sample-review".to_owned(),
        source: ReviewSource::Local,
        repo_id: "sample-repo".to_owned(),
        submodule_path: None,
        target: ReviewTarget::CommitRange {
            base_oid: "a1b2c3d4e5f60718293a00000000000000000000".to_owned(),
            target_oid: "9f8e7d6c5b4a3210fedc00000000000000000000".to_owned(),
            branch_name: Some("feat/checkout-retry".to_owned()),
        },
        reviewer: ReviewAuthorRef {
            name: "Reviewer".to_owned(),
            email: "reviewer@example.com".to_owned(),
        },
        reviewees: vec![ReviewAuthorRef {
            name: "Author".to_owned(),
            email: "author@example.com".to_owned(),
        }],
        verdict: ReviewVerdict::ChangesRequested,
        summary: summary.to_owned(),
        comments: vec![
            ReviewComment {
                id: c1_id.clone(),
                path: "src/checkout.rs".to_owned(),
                side: Some("modified".to_owned()),
                start_line: Some(42),
                end_line: Some(46),
                severity: ReviewSeverity::Blocker,
                category: ReviewCategory::Bug,
                body: body_blocker.to_owned(),
                target_author: None,
                resolved: false,
                created_at: 1_760_000_000,
                code_excerpt: Some(
                    "pub fn charge(req: &ChargeReq) -> Result<()> {\n    retry_charge(&req.order_id)\n}"
                        .to_owned(),
                ),
                extra_snippets: vec![ReviewCodeSnippet {
                    path: "src/retry.rs".to_owned(),
                    side: Some("modified".to_owned()),
                    start_line: Some(10),
                    end_line: Some(14),
                    code_excerpt: Some(
                        "pub fn retry_charge(order_id: &str) -> Result<()> {\n    gateway::send(order_id)\n}"
                            .to_owned(),
                    ),
                }],
            },
            ReviewComment {
                id: c2_id.clone(),
                path: "src/handler.rs".to_owned(),
                side: Some("modified".to_owned()),
                start_line: Some(18),
                end_line: Some(21),
                severity: ReviewSeverity::Suggestion,
                category: ReviewCategory::Style,
                body: body_suggestion.to_owned(),
                target_author: None,
                resolved: true,
                created_at: 1_760_000_010,
                code_excerpt: Some(
                    "Err(GatewayError::Timeout) => return Err(ApiError::Retryable),".to_owned(),
                ),
                extra_snippets: Vec::new(),
            },
        ],
        total_files: 3,
        covered_commits: 2,
        covered_insertions: 68,
        covered_deletions: 14,
        created_at: 1_760_000_000,
        updated_at: 1_760_000_020,
    };

    let mut excerpts = HashMap::new();
    excerpts.insert(
        c1_id,
        "pub fn charge(req: &ChargeReq) -> Result<()> {\n    retry_charge(&req.order_id)\n}"
            .to_owned(),
    );
    excerpts.insert(
        c2_id,
        "Err(GatewayError::Timeout) => return Err(ApiError::Retryable),".to_owned(),
    );
    (record, excerpts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::{
        MarkdownExportOptions, MarkdownTemplatePreset, format_review_markdown_with_options,
    };

    #[test]
    fn validate_template_detects_unclosed_if_stray_endif_and_unknown_vars() {
        assert!(validate_template(DEFAULT_CUSTOM_REPORT_TEMPLATE, false).is_empty());
        assert!(validate_template(DEFAULT_CUSTOM_COMMENT_TEMPLATE, true).is_empty());

        let diags = validate_template("{{#if summary}} {{bogus_var}}", false);
        assert!(diags.iter().any(|d| matches!(
            &d.kind,
            TemplateDiagnosticKind::UnknownVariable(v) if v == "bogus_var"
        )));
        assert!(
            diags
                .iter()
                .any(|d| matches!(d.kind, TemplateDiagnosticKind::UnclosedIf { count: 1 }))
        );

        let stray = validate_template("{{file}} {{/if}}", true);
        assert!(
            stray
                .iter()
                .any(|d| matches!(d.kind, TemplateDiagnosticKind::StrayEndIf))
        );
    }

    #[test]
    fn sample_preview_record_renders_multi_snippet_and_resolved_filters() {
        let (record, excerpts) = sample_preview_review_record(MarkdownLocale::ZhCn);
        assert_eq!(record.comments.len(), 2);
        assert_eq!(record.comments[0].snippet_count(), 2);
        let md = format_review_markdown_with_options(
            &record,
            "GitHunk",
            &excerpts,
            &MarkdownExportOptions {
                locale: MarkdownLocale::ZhCn,
                preset: MarkdownTemplatePreset::Custom,
                include_resolved: false,
                include_code_excerpts: true,
                custom_report_template: Some(DEFAULT_CUSTOM_REPORT_TEMPLATE.to_owned()),
                custom_comment_template: Some(
                    "[{{snippet_count}}] {{locations}}\n{{body_quoted}}\n{{code_block}}".to_owned(),
                ),
            },
        );
        assert!(md.contains("[2] src/checkout.rs:L42–L46, src/retry.rs:L10–L14"));
        assert!(md.contains("retry_charge"));
        assert!(!md.contains("src/handler.rs"));
    }
}
