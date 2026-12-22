use std::path::PathBuf;

use githunk_logger::app_log::{self, AppLogLevel};
use githunk_logger::oplog;
use web_time::Instant;

use crate::ForgeError;
use crate::http::{ForgeHttpRequest, ForgeHttpResponse, extract_error_detail};

const GITHUB_API_HOST: &str = "api.github.com";
const GITHUB_HOST: &str = "github.com";

const SENSITIVE_QUERY_KEYS: &[&str] = &[
    "access_token",
    "private_token",
    "client_secret",
    "refresh_token",
    "code",
    "token",
    "password",
    "secret",
];

/// Redacts embedded URL credentials (`scheme://user:pass@host`) and sensitive
/// query parameters before writing a Forge API URL to application or repo logs.
pub fn redact_url_for_log(url: &str) -> String {
    let without_userinfo = redact_userinfo(url);
    let Some((base, query_and_frag)) = without_userinfo.split_once('?') else {
        return without_userinfo;
    };
    let (query, fragment) = match query_and_frag.split_once('#') {
        Some((q, f)) => (q, Some(f)),
        None => (query_and_frag, None),
    };
    let mut redacted_query = String::with_capacity(query.len());
    for (idx, pair) in query.split('&').enumerate() {
        if idx > 0 {
            redacted_query.push('&');
        }
        if let Some((key, value)) = pair.split_once('=') {
            let key_lower = key.to_ascii_lowercase();
            if SENSITIVE_QUERY_KEYS.contains(&key_lower.as_str()) {
                redacted_query.push_str(key);
                redacted_query.push_str("=***");
            } else {
                redacted_query.push_str(key);
                redacted_query.push('=');
                redacted_query.push_str(value);
            }
        } else {
            redacted_query.push_str(pair);
        }
    }
    let mut out = format!("{base}?{redacted_query}");
    if let Some(frag) = fragment {
        out.push('#');
        out.push_str(frag);
    }
    out
}

fn redact_userinfo(url: &str) -> String {
    let Some(scheme_pos) = url.find("://") else {
        return url.to_owned();
    };
    let auth_start = scheme_pos + 3;
    let rest = &url[auth_start..];
    let authority_end = rest
        .find(['/', '?', '#'])
        .map_or(url.len(), |rel| auth_start + rel);
    let authority = &url[auth_start..authority_end];
    let Some(at_rel) = authority.rfind('@') else {
        return url.to_owned();
    };
    let mut out = String::with_capacity(url.len());
    out.push_str(&url[..auth_start]);
    out.push_str("***@");
    out.push_str(&authority[at_rel + 1..]);
    out.push_str(&url[authority_end..]);
    out
}

use crate::auth::percent_decode_strict as percent_decode;

fn split_host_and_path(url: &str) -> Option<(String, &str)> {
    let trimmed = url.trim();
    let scheme_pos = trimmed.find("://")?;
    let after_scheme = &trimmed[scheme_pos + 3..];
    let (authority, path_and_query) = match after_scheme.find('/') {
        Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
        None => (after_scheme, ""),
    };
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = host_port.trim().to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let path = path_and_query
        .split(['?', '#'])
        .next()
        .unwrap_or(path_and_query);
    Some((host, path))
}

fn validate_repo_segments(segments: &[&str]) -> bool {
    segments.len() >= 2
        && segments
            .iter()
            .all(|seg| !seg.is_empty() && *seg != "." && *seg != "..")
}

/// Infers the Forge virtual repository root (`/{host}/{namespace}/{name}`)
/// targeted by an HTTP API request so remote repository API calls also appear
/// in that repository's Repo Log (`oplog`).
pub fn infer_virtual_repo_dir(url: &str, body: Option<&str>) -> Option<PathBuf> {
    let (host, path) = split_host_and_path(url)?;

    // 1. GitHub REST (`/repos/{owner}/{name}...`) and GitHub Enterprise REST
    //    (`/api/v3/repos/{owner}/{name}...`).
    let gh_repos_rest = if host == GITHUB_API_HOST {
        path.strip_prefix("/repos/").map(|rest| (GITHUB_HOST, rest))
    } else {
        path.strip_prefix("/api/v3/repos/")
            .map(|rest| (host.as_str(), rest))
    };
    if let Some((repo_host, rest)) = gh_repos_rest {
        let mut parts = rest.split('/');
        let owner = parts.next().and_then(percent_decode)?;
        let name = parts.next().and_then(percent_decode)?;
        let segs = [owner.as_str(), name.as_str()];
        if validate_repo_segments(&segs) {
            return Some(PathBuf::from(format!("/{repo_host}/{owner}/{name}")));
        }
        return None;
    }

    // 2. GitLab REST v4 (`/api/v4/projects/{url_encoded_path}...`).
    if let Some(rest) = path.strip_prefix("/api/v4/projects/") {
        let encoded_project = rest.split('/').next()?;
        let decoded = percent_decode(encoded_project)?;
        let segs: Vec<&str> = decoded.split('/').collect();
        if validate_repo_segments(&segs) {
            return Some(PathBuf::from(format!("/{host}/{decoded}")));
        }
        return None;
    }

    // 3. GitHub GraphQL (`/graphql` or `/api/graphql`).
    let graphql_repo_host = if host == GITHUB_API_HOST && path == "/graphql" {
        Some(GITHUB_HOST)
    } else if path == "/api/graphql" {
        Some(host.as_str())
    } else {
        None
    };
    if let Some(repo_host) = graphql_repo_host {
        let body = body?;
        let payload: serde_json::Value = serde_json::from_str(body).ok()?;
        let vars = payload.get("variables")?;
        let owner = vars.get("owner")?.as_str()?.trim();
        let name = vars.get("name")?.as_str()?.trim();
        if validate_repo_segments(&[owner, name]) {
            return Some(PathBuf::from(format!("/{repo_host}/{owner}/{name}")));
        }
    }

    None
}

/// Records a completed Forge HTTP API request into `app_log` (under the
/// `"forge"` category) and, when the request targets a specific repository,
/// into `oplog` scoped to its virtual repository path (`/{host}/{namespace}/{name}`).
pub fn record_http_api_log(
    request: &ForgeHttpRequest,
    started: Instant,
    result: &Result<ForgeHttpResponse, ForgeError>,
) {
    let method = request.method.as_str();
    let redacted_url = redact_url_for_log(&request.url);
    let elapsed_ms = started.elapsed().as_millis();
    let repo_dir = infer_virtual_repo_dir(&request.url, request.body.as_deref());

    match result {
        Ok(response) if (200..300).contains(&response.status) => {
            let summary = format!("HTTP {} ({}B)", response.status, response.body.len());
            app_log::timed_level(
                AppLogLevel::Info,
                "forge",
                method,
                format!("{redacted_url} -> {summary}"),
                started,
            );
            if let Some(dir) = repo_dir {
                oplog::record_command(&dir, method, &redacted_url, elapsed_ms, true, &summary, "");
            }
        }
        Ok(response) => {
            let level = if response.status >= 500 {
                AppLogLevel::Error
            } else {
                AppLogLevel::Warn
            };
            let detail = extract_error_detail(&response.body);
            let summary = if detail.is_empty() {
                format!("HTTP {}", response.status)
            } else {
                format!("HTTP {}: {detail}", response.status)
            };
            app_log::timed_level(
                level,
                "forge",
                method,
                format!("{redacted_url} -> {summary}"),
                started,
            );
            if let Some(dir) = repo_dir {
                oplog::record_command(&dir, method, &redacted_url, elapsed_ms, false, "", &summary);
            }
        }
        Err(err) => {
            let err_text = err.to_string();
            app_log::timed_level(
                AppLogLevel::Error,
                "forge",
                method,
                format!("{redacted_url} -> {err_text}"),
                started,
            );
            if let Some(dir) = repo_dir {
                oplog::record_command(
                    &dir,
                    method,
                    &redacted_url,
                    elapsed_ms,
                    false,
                    "",
                    &err_text,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpMethod;

    fn https_url(authority_and_path: &str) -> String {
        format!("https:{}{}{authority_and_path}", '/', '/')
    }

    #[test]
    fn redact_url_for_log_masks_credentials_and_sensitive_query_params() {
        let host = ["gitlab", "example"].join(".");
        let url = https_url(&format!(
            "alice:ghp_secret@{host}/api/v4/projects?per_page=100&private_token=glpat-123&access_token=abc#frag"
        ));
        assert_eq!(
            redact_url_for_log(&url),
            https_url(&format!(
                "***@{host}/api/v4/projects?per_page=100&private_token=***&access_token=***#frag"
            ))
        );
    }

    #[test]
    fn infer_virtual_repo_dir_handles_github_ghes_gitlab_and_graphql() {
        let ghes_host = ["git", "corp", "local"].join(".");
        let gitlab_host = ["gitlab", "com"].join(".");
        assert_eq!(
            infer_virtual_repo_dir(
                &https_url(&format!(
                    "{GITHUB_API_HOST}/repos/octocat/hello-world/branches?per_page=100"
                )),
                None
            ),
            Some(PathBuf::from(format!("/{GITHUB_HOST}/octocat/hello-world")))
        );
        assert_eq!(
            infer_virtual_repo_dir(
                &https_url(&format!("{ghes_host}/api/v3/repos/team/service/commits")),
                None
            ),
            Some(PathBuf::from(format!("/{ghes_host}/team/service")))
        );
        assert_eq!(
            infer_virtual_repo_dir(
                &https_url(&format!(
                    "{gitlab_host}/api/v4/projects/org%2Fsub%2Frepo/repository/commits?all=true"
                )),
                None
            ),
            Some(PathBuf::from(format!("/{gitlab_host}/org/sub/repo")))
        );
        assert_eq!(
            infer_virtual_repo_dir(
                &https_url(&format!("{GITHUB_API_HOST}/graphql")),
                Some(r#"{"query":"...","variables":{"owner":"octocat","name":"hello-world"}}"#)
            ),
            Some(PathBuf::from(format!("/{GITHUB_HOST}/octocat/hello-world")))
        );
        assert_eq!(
            infer_virtual_repo_dir(
                &https_url(&format!("{ghes_host}/api/graphql")),
                Some(r#"{"variables":{"owner":"corp","name":"app"}}"#)
            ),
            Some(PathBuf::from(format!("/{ghes_host}/corp/app")))
        );
        assert_eq!(
            infer_virtual_repo_dir(&https_url(&format!("{GITHUB_API_HOST}/user")), None),
            None
        );
        assert_eq!(
            infer_virtual_repo_dir(
                &https_url(&format!("{gitlab_host}/api/v4/projects/42/issues")),
                None
            ),
            None
        );
    }

    #[test]
    fn record_http_api_log_writes_to_app_log_and_repo_oplog() {
        let marker = "forge-http-log-unit-test-repo";
        let repo_dir = PathBuf::from(format!("/{GITHUB_HOST}/octocat/{marker}"));
        let ok_url = https_url(&format!(
            "{GITHUB_API_HOST}/repos/octocat/{marker}/branches?per_page=100"
        ));
        let ok_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: ok_url,
            headers: vec![("Authorization".into(), "Bearer super-secret-token".into())],
            body: None,
        };
        let ok_resp = ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"[{"name":"main"}]"#.into(),
        };
        record_http_api_log(&ok_req, Instant::now(), &Ok(ok_resp));

        let graphql_url = https_url(&format!("{GITHUB_API_HOST}/graphql"));
        let err_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: graphql_url.clone(),
            headers: Vec::new(),
            body: Some(format!(
                r#"{{"variables":{{"owner":"octocat","name":"{marker}"}}}}"#
            )),
        };
        let err_resp = ForgeHttpResponse {
            status: 403,
            headers: Vec::new(),
            body: r#"{"message":"API rate limit exceeded"}"#.into(),
        };
        record_http_api_log(&err_req, Instant::now(), &Ok(err_resp));

        let app_entries: Vec<_> = app_log::entries()
            .into_iter()
            .filter(|e| {
                e.category == "forge"
                    && (e.detail.contains(marker) || e.detail.contains("rate limit"))
            })
            .collect();
        assert!(app_entries.iter().any(|e| {
            e.level == AppLogLevel::Info
                && e.action == "GET"
                && e.detail.contains("HTTP 200")
                && !e.detail.contains("super-secret-token")
        }));
        assert!(app_entries.iter().any(|e| {
            e.level == AppLogLevel::Warn
                && e.action == "POST"
                && e.detail.contains("HTTP 403: API rate limit exceeded")
        }));

        let repo_entries = oplog::entries_for_directories(&[repo_dir]);
        assert_eq!(repo_entries.len(), 2);
        match &repo_entries[0].kind {
            oplog::OpLogKind::Command {
                program,
                arguments,
                succeeded,
                stdout,
                stderr,
                ..
            } => {
                assert_eq!(program, "GET");
                assert!(arguments.contains(marker));
                assert!(*succeeded);
                assert!(stdout.contains("HTTP 200"));
                assert!(stderr.is_empty());
            }
            other => panic!("expected Command entry, got {other:?}"),
        }
        match &repo_entries[1].kind {
            oplog::OpLogKind::Command {
                program,
                arguments,
                succeeded,
                stderr,
                ..
            } => {
                assert_eq!(program, "POST");
                assert_eq!(arguments, &graphql_url);
                assert!(!*succeeded);
                assert!(stderr.contains("HTTP 403: API rate limit exceeded"));
            }
            other => panic!("expected Command entry, got {other:?}"),
        }
    }
}
