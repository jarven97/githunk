use std::sync::Arc;

use githunk_plugin_forge_api::http::{ForgeFuture, ForgeHttpRequest, HttpMethod, map_http_error};
use githunk_plugin_forge_api::{
    CiState, CiStatusSummary, CreateIssueRequest, CreatePrRequest, ForgeComment, ForgeRepoRef,
    ForgeStateFilter, ForgeUser, IssueDetail, IssueSummary, ListIssueQuery, ListPrQuery,
    PullRequestDetail, PullRequestSummary, ReviewDecision, SubmitReviewRequest,
    percent_encode_query,
};

use crate::GitHubForgeProvider;
use crate::dto::{GhCheckRunsResponse, GhComment, GhIssue, GhPullRequest, GhUser};

impl GitHubForgeProvider {
    pub(crate) fn list_pull_requests_impl(
        &self,
        repo: &ForgeRepoRef,
        query: ListPrQuery,
    ) -> ForgeFuture<Vec<PullRequestSummary>> {
        let state = match query.state {
            ForgeStateFilter::Open => "open",
            ForgeStateFilter::Closed => "closed",
            ForgeStateFilter::All => "all",
        };
        let url = format!(
            "{}/repos/{}/{}/pulls?state={state}&page={}&per_page={}",
            Self::api_base_url(&repo.host),
            repo.namespace,
            repo.name,
            query.effective_page(),
            query.effective_per_page()
        );
        let request = ForgeHttpRequest {
            method: HttpMethod::Get,
            url,
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(request).await?;
            let items: Vec<GhPullRequest> = Self::parse_json(&host, &response)?;
            Ok(items.into_iter().map(GhPullRequest::into_summary).collect())
        })
    }

    pub(crate) fn get_pull_request_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<PullRequestDetail> {
        let base = Self::api_base_url(&repo.host);
        let pr_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{base}/repos/{}/{}/pulls/{number}",
                repo.namespace, repo.name
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let comments_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{base}/repos/{}/{}/issues/{number}/comments?per_page=100",
                repo.namespace, repo.name
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let pr_resp = transport.send(pr_req).await?;
            let pr: GhPullRequest = Self::parse_json(&host, &pr_resp)?;
            let comments_resp = transport.send(comments_req).await?;
            let comments: Vec<GhComment> = Self::parse_json(&host, &comments_resp)?;
            let body = pr.body.clone().unwrap_or_default();
            let mergeable = pr.mergeable;
            let head_sha = pr.head.sha.clone();
            let base_sha = pr.base.sha.clone();
            let node_id = pr.node_id.clone();
            let changed_files_count = pr.changed_files;
            Ok(PullRequestDetail {
                summary: pr.into_summary(),
                body,
                mergeable,
                head_sha,
                base_sha,
                node_id,
                changed_files_count,
                comments: comments.into_iter().map(GhComment::into_comment).collect(),
            })
        })
    }

    pub(crate) fn create_pull_request_impl(
        &self,
        repo: &ForgeRepoRef,
        request: CreatePrRequest,
    ) -> ForgeFuture<PullRequestSummary> {
        let payload = serde_json::json!({
            "title": request.title,
            "body": request.body,
            "head": request.source_branch,
            "base": request.target_branch,
            "draft": request.draft,
        });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!(
                "{}/repos/{}/{}/pulls",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name
            ),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let pr: GhPullRequest = Self::parse_json(&host, &response)?;
            Ok(pr.into_summary())
        })
    }

    pub(crate) fn submit_review_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        request: SubmitReviewRequest,
    ) -> ForgeFuture<()> {
        let event = match request.decision {
            ReviewDecision::Comment => "COMMENT",
            ReviewDecision::Approve => "APPROVE",
            ReviewDecision::RequestChanges => "REQUEST_CHANGES",
        };
        let comments: Vec<serde_json::Value> = request
            .inline_comments
            .into_iter()
            .map(|c| {
                let side = c
                    .side
                    .unwrap_or(githunk_plugin_forge_api::PrDiffSide::Right);
                let mut item = serde_json::json!({
                    "path": c.path,
                    "line": c.line,
                    "side": side.as_github_str(),
                    "body": c.body,
                });
                if let Some(start_line) = c.start_line
                    && start_line < c.line
                {
                    let start_side = c.start_side.unwrap_or(side);
                    item["start_line"] = serde_json::json!(start_line);
                    item["start_side"] = serde_json::json!(start_side.as_github_str());
                }
                item
            })
            .collect();
        let mut payload = serde_json::json!({
            "body": request.body,
            "event": event,
        });
        if let Some(commit_id) = request.commit_id {
            payload["commit_id"] = serde_json::Value::String(commit_id);
        }
        if !comments.is_empty() {
            payload["comments"] = serde_json::Value::Array(comments);
        }
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!(
                "{}/repos/{}/{}/pulls/{number}/reviews",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name
            ),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            if !(200..300).contains(&response.status) {
                return Err(map_http_error(&host, &response));
            }
            Ok(())
        })
    }

    pub(crate) fn list_issues_impl(
        &self,
        repo: &ForgeRepoRef,
        query: ListIssueQuery,
    ) -> ForgeFuture<Vec<IssueSummary>> {
        let state = match query.state {
            ForgeStateFilter::Open => "open",
            ForgeStateFilter::Closed => "closed",
            ForgeStateFilter::All => "all",
        };
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}/issues?state={state}&page={}&per_page={}",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name,
                query.effective_page(),
                query.effective_per_page()
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GhIssue> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .filter(|item| item.pull_request.is_none())
                .map(GhIssue::into_summary)
                .collect())
        })
    }

    pub(crate) fn get_issue_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<IssueDetail> {
        let base = Self::api_base_url(&repo.host);
        let issue_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{base}/repos/{}/{}/issues/{number}",
                repo.namespace, repo.name
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let comments_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{base}/repos/{}/{}/issues/{number}/comments?per_page=100",
                repo.namespace, repo.name
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let issue_resp = transport.send(issue_req).await?;
            let issue: GhIssue = Self::parse_json(&host, &issue_resp)?;
            let comments_resp = transport.send(comments_req).await?;
            let comments: Vec<GhComment> = Self::parse_json(&host, &comments_resp)?;
            let body = issue.body.clone().unwrap_or_default();
            Ok(IssueDetail {
                summary: issue.into_summary(),
                body,
                comments: comments.into_iter().map(GhComment::into_comment).collect(),
            })
        })
    }

    pub(crate) fn create_issue_impl(
        &self,
        repo: &ForgeRepoRef,
        request: CreateIssueRequest,
    ) -> ForgeFuture<IssueSummary> {
        let payload = serde_json::json!({
            "title": request.title,
            "body": request.body,
            "labels": request.labels,
        });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!(
                "{}/repos/{}/{}/issues",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name
            ),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let issue: GhIssue = Self::parse_json(&host, &response)?;
            Ok(issue.into_summary())
        })
    }

    pub(crate) fn create_issue_comment_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        body: &str,
    ) -> ForgeFuture<ForgeComment> {
        let payload = serde_json::json!({ "body": body });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!(
                "{}/repos/{}/{}/issues/{number}/comments",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name
            ),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let comment: GhComment = Self::parse_json(&host, &response)?;
            Ok(comment.into_comment())
        })
    }

    pub(crate) fn list_mentionable_users_impl(
        &self,
        repo: &ForgeRepoRef,
    ) -> ForgeFuture<Vec<ForgeUser>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}/assignees?per_page=100",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let users: Vec<GhUser> = Self::parse_json(&host, &response)?;
            Ok(users.into_iter().map(Into::into).collect())
        })
    }

    // ---- Account Repositories & CI ----

    pub(crate) fn get_branch_ci_status_impl(
        &self,
        repo: &ForgeRepoRef,
        git_ref: &str,
    ) -> ForgeFuture<CiStatusSummary> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}/commits/{}/check-runs",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name,
                percent_encode_query(git_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let parsed: GhCheckRunsResponse = Self::parse_json(&host, &response)?;
            let mut passed = 0u32;
            let mut failed = 0u32;
            let mut pending = 0u32;
            let mut target_url = None;
            for run in &parsed.check_runs {
                if target_url.is_none() {
                    target_url = run.html_url.clone();
                }
                if run.status != "completed" {
                    pending += 1;
                } else {
                    match run.conclusion.as_deref() {
                        Some("success" | "neutral" | "skipped") => passed += 1,
                        Some("failure" | "timed_out" | "action_required" | "cancelled") => {
                            failed += 1
                        }
                        _ => pending += 1,
                    }
                }
            }
            let state = if failed > 0 {
                CiState::Failure
            } else if pending > 0 {
                CiState::Pending
            } else if passed > 0 {
                CiState::Success
            } else {
                CiState::Unknown
            };
            Ok(CiStatusSummary {
                state,
                total_count: parsed.total_count,
                passed_count: passed,
                failed_count: failed,
                pending_count: pending,
                target_url,
            })
        })
    }

    // ---- Clone-less Virtual Workspace / Git Data API ----
}
