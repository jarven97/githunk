use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Custom user-configured autolink rule (e.g. Jira `PROJ-\d+` -> URL template
/// containing `{key}`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutolinkRule {
    pub name: String,
    pub pattern: String,
    pub url_template: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutolinkTarget {
    /// GitHub / GitLab issue or PR reference (`#123` or `owner/repo#123`).
    IssueOrPr {
        number: u64,
        repo_override: Option<String>,
    },
    /// GitLab Merge Request reference (`!45` or `group/repo!45`).
    GitLabMr {
        number: u64,
        repo_override: Option<String>,
    },
    /// Custom regex rule match (e.g. Jira ticket).
    Custom {
        rule_name: String,
        key: String,
        url: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutolinkSpan {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub target: AutolinkTarget,
    pub closing_keyword: Option<String>,
}

const MAX_CUSTOM_REGEX_CACHE: usize = 128;

fn builtin_issue_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:(?P<kw>fixes|fixed|fix|closes|closed|close|resolves|resolved|resolve)\s+)?(?:(?P<repo>[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_.-]+)+))?(?P<sigil>[#!])(?P<num>[1-9][0-9]*)\b",
        )
        .expect("valid builtin autolink regex")
    })
}

struct RegexCache {
    entries: HashMap<String, Option<Regex>>,
    order: VecDeque<String>,
}

fn cached_custom_regex(pattern: &str) -> Option<Regex> {
    static CACHE: OnceLock<Mutex<RegexCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        Mutex::new(RegexCache {
            entries: HashMap::new(),
            order: VecDeque::new(),
        })
    });
    if let Ok(mut guard) = cache.lock()
        && let Some(compiled) = guard.entries.get(pattern).cloned()
    {
        if let Some(pos) = guard.order.iter().position(|k| k == pattern) {
            guard.order.remove(pos);
        }
        guard.order.push_back(pattern.to_owned());
        return compiled;
    }
    let compiled = Regex::new(pattern).ok();
    if let Ok(mut guard) = cache.lock() {
        if !guard.entries.contains_key(pattern) {
            while guard.entries.len() >= MAX_CUSTOM_REGEX_CACHE {
                if let Some(oldest) = guard.order.pop_front() {
                    guard.entries.remove(&oldest);
                } else {
                    break;
                }
            }
            guard.order.push_back(pattern.to_owned());
        }
        guard.entries.insert(pattern.to_owned(), compiled.clone());
    }
    compiled
}

/// Parses `#123`, `!45`, `Fixes #123`, `owner/repo#42`, and optional custom
/// regex autolink rules from commit messages, PR descriptions, or comments.
pub fn parse_autolinks(text: &str, custom_rules: &[AutolinkRule]) -> Vec<AutolinkSpan> {
    let mut spans = Vec::new();
    let bytes = text.as_bytes();

    for caps in builtin_issue_regex().captures_iter(text) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        // Avoid matching inside URLs (`https://...#123`) or mid-identifier (`foo#123`).
        if full.start() > 0 {
            let prev = bytes[full.start() - 1];
            if prev.is_ascii_alphanumeric() || prev == b'/' || prev == b'_' || prev == b'-' {
                continue;
            }
        }
        let Ok(number) = caps["num"].parse::<u64>() else {
            continue;
        };
        let repo_override = caps.name("repo").map(|m| m.as_str().to_owned());
        let closing_keyword = caps.name("kw").map(|m| m.as_str().to_ascii_lowercase());
        let target = if &caps["sigil"] == "!" {
            AutolinkTarget::GitLabMr {
                number,
                repo_override,
            }
        } else {
            AutolinkTarget::IssueOrPr {
                number,
                repo_override,
            }
        };
        spans.push(AutolinkSpan {
            start: full.start(),
            end: full.end(),
            text: full.as_str().to_owned(),
            target,
            closing_keyword,
        });
    }

    for rule in custom_rules {
        let Some(re) = cached_custom_regex(&rule.pattern) else {
            continue;
        };
        for m in re.find_iter(text) {
            if spans.iter().any(|s| m.start() < s.end && m.end() > s.start) {
                continue;
            }
            let key = m.as_str().to_owned();
            let url = rule.url_template.replace("{key}", &key);
            spans.push(AutolinkSpan {
                start: m.start(),
                end: m.end(),
                text: key.clone(),
                target: AutolinkTarget::Custom {
                    rule_name: rule.name.clone(),
                    key,
                    url,
                },
                closing_keyword: None,
            });
        }
    }

    spans.sort_by_key(|s| s.start);
    spans
}

/// Generates a clean, Git-safe branch name from an issue number and title
/// (e.g. `fix/123-oauth-login`).
pub fn branch_name_for_issue(number: u64, title: &str, prefix: &str) -> String {
    let clean_prefix = prefix.trim().trim_matches('/');
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    let body = if slug.is_empty() {
        format!("issue-{number}")
    } else {
        format!("{number}-{slug}")
    };
    if clean_prefix.is_empty() {
        body
    } else {
        format!("{clean_prefix}/{body}")
    }
}

/// Locates a standard GitHub or GitLab PR/MR template path from a repository's
/// file list.
pub fn find_pr_template_path<'a>(paths: &[&'a str]) -> Option<&'a str> {
    const PRIORITY: &[&str] = &[
        ".github/pull_request_template.md",
        "pull_request_template.md",
        "docs/pull_request_template.md",
        ".gitlab/merge_request_templates/default.md",
    ];
    for candidate in PRIORITY {
        if let Some(found) = paths
            .iter()
            .copied()
            .find(|p| p.eq_ignore_ascii_case(candidate))
        {
            return Some(found);
        }
    }
    paths.iter().copied().find(|p| {
        let lower = p.to_ascii_lowercase();
        (lower.starts_with(".github/pull_request_template/")
            || lower.starts_with(".gitlab/merge_request_templates/"))
            && lower.ends_with(".md")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_gitlab_cross_repo_and_custom_autolinks() {
        let rules = vec![AutolinkRule {
            name: "Jira".into(),
            pattern: r"\bPROJ-[0-9]+\b".into(),
            url_template: "https://jira.example.test/browse/{key}".into(),
        }];
        let msg = "Fixes #42 and relates to org/core!19 (PROJ-108), ignore foo#99";
        let spans = parse_autolinks(msg, &rules);
        assert_eq!(spans.len(), 3);

        assert_eq!(
            spans[0].target,
            AutolinkTarget::IssueOrPr {
                number: 42,
                repo_override: None,
            }
        );
        assert_eq!(spans[0].closing_keyword.as_deref(), Some("fixes"));

        assert_eq!(
            spans[1].target,
            AutolinkTarget::GitLabMr {
                number: 19,
                repo_override: Some("org/core".into()),
            }
        );

        assert_eq!(
            spans[2].target,
            AutolinkTarget::Custom {
                rule_name: "Jira".into(),
                key: "PROJ-108".into(),
                url: "https://jira.example.test/browse/PROJ-108".into(),
            }
        );
    }

    #[test]
    fn generates_git_safe_branch_name_and_finds_pr_templates() {
        assert_eq!(
            branch_name_for_issue(123, "Add OAuth Device Flow & PKCE!", "feat"),
            "feat/123-add-oauth-device-flow-pkce"
        );
        assert_eq!(
            branch_name_for_issue(88, "修复中文标题", "fix"),
            "fix/issue-88"
        );

        let files = [
            "README.md",
            ".github/PULL_REQUEST_TEMPLATE.md",
            ".gitlab/merge_request_templates/Default.md",
        ];
        assert_eq!(
            find_pr_template_path(&files),
            Some(".github/PULL_REQUEST_TEMPLATE.md")
        );
    }
}
