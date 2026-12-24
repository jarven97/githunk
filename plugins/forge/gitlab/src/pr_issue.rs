use std::sync::Arc;

use githunk_plugin_forge_api::http::{ForgeFuture, ForgeHttpRequest, HttpMethod, map_http_error};
use githunk_plugin_forge_api::{
    CiState, CiStatusSummary, CreateIssueRequest, CreatePrRequest, ForgeComment, ForgeRepoRef,
    ForgeStateFilter, ForgeUser, IssueDetail, IssueSummary, ListIssueQuery, ListPrQuery,
    PullRequestDetail, PullRequestSummary, ReviewDecision, SubmitReviewRequest,
    percent_encode_query,
};

use crate::GitLabForgeProvider;
use crate::dto::{GlIssue, GlMergeRequest, GlNote, GlPipelineDetail, GlUser};

impl GitLabForgeProvider {
    pub(crate) fn list_pull_requests_impl(
        &self,
        repo: &ForgeRepoRef,
        query: ListPrQuery,
    ) -> ForgeFuture<Vec<PullRequestSummary>> {
        let state = match query.state {
            ForgeStateFilter::Open => "opened",
            ForgeStateFilter::Closed => "closed",
            ForgeStateFilter::All => "all",
        };
        let request = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/merge_requests?state={state}&page={}&per_page={}",
                Self::api_project_base(repo),
                query.effective_page(),
                query.effective_per_page()
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(request).await?;
            let items: Vec<GlMergeRequest> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(GlMergeRequest::into_summary)
                .collect())
        })
    }

    pub(crate) fn get_pull_request_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<PullRequestDetail> {
        let base = Self::api_project_base(repo);
        let mr_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/merge_requests/{number}"),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let notes_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/merge_requests/{number}/notes?per_page=100"),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let mr_resp = transport.send(mr_req).await?;
            let mr: GlMergeRequest = Self::parse_json(&host, &mr_resp)?;
            let notes_resp = transport.send(notes_req).await?;
            let notes: Vec<GlNote> = Self::parse_json(&host, &notes_resp)?;
            let body = mr.description.clone().unwrap_or_default();
            let mergeable = mr
                .detailed_merge_status
                .as_deref()
                .map(|status| status == "mergeable");
            let head_sha = mr.sha.clone();
            Ok(PullRequestDetail {
                summary: mr.into_summary(),
                body,
                mergeable,
                head_sha,
                base_sha: None,
                node_id: None,
                changed_files_count: None,
                comments: notes
                    .into_iter()
                    .filter(|n| !n.system)
                    .map(GlNote::into_comment)
                    .collect(),
            })
        })
    }

    pub(crate) fn create_pull_request_impl(
        &self,
        repo: &ForgeRepoRef,
        request: CreatePrRequest,
    ) -> ForgeFuture<PullRequestSummary> {
        let title = if request.draft && !request.title.starts_with("Draft:") {
            format!("Draft: {}", request.title)
        } else {
            request.title
        };
        let payload = serde_json::json!({
            "title": title,
            "description": request.body,
            "source_branch": request.source_branch,
            "target_branch": request.target_branch,
        });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/merge_requests", Self::api_project_base(repo)),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let mr: GlMergeRequest = Self::parse_json(&host, &response)?;
            Ok(mr.into_summary())
        })
    }

    pub(crate) fn submit_review_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        request: SubmitReviewRequest,
    ) -> ForgeFuture<()> {
        let base = Self::api_project_base(repo);
        let headers_json = self.build_headers(&repo.host, true);
        let headers_empty = self.build_headers(&repo.host, false);
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);

        Box::pin(async move {
            let mut full_body = request.body.trim().to_owned();
            if !request.inline_comments.is_empty() {
                if !full_body.is_empty() {
                    full_body.push_str("\n\n");
                }
                for comment in &request.inline_comments {
                    full_body.push_str(&format!(
                        "- `{}:{}`: {}\n",
                        comment.path, comment.line, comment.body
                    ));
                }
            }
            if !full_body.is_empty() {
                let note_req = ForgeHttpRequest {
                    method: HttpMethod::Post,
                    url: format!("{base}/merge_requests/{number}/notes"),
                    headers: headers_json.clone(),
                    body: Some(serde_json::json!({ "body": full_body }).to_string()),
                };
                let resp = transport.send(note_req).await?;
                if !(200..300).contains(&resp.status) {
                    return Err(map_http_error(&host, &resp));
                }
            }
            if matches!(request.decision, ReviewDecision::Approve) {
                let approve_req = ForgeHttpRequest {
                    method: HttpMethod::Post,
                    url: format!("{base}/merge_requests/{number}/approve"),
                    headers: headers_empty,
                    body: None,
                };
                let resp = transport.send(approve_req).await?;
                if !(200..300).contains(&resp.status) {
                    return Err(map_http_error(&host, &resp));
                }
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
            ForgeStateFilter::Open => "opened",
            ForgeStateFilter::Closed => "closed",
            ForgeStateFilter::All => "all",
        };
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/issues?state={state}&page={}&per_page={}",
                Self::api_project_base(repo),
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
            let items: Vec<GlIssue> = Self::parse_json(&host, &response)?;
            Ok(items.into_iter().map(GlIssue::into_summary).collect())
        })
    }

    pub(crate) fn get_issue_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<IssueDetail> {
        let base = Self::api_project_base(repo);
        let issue_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/issues/{number}"),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let notes_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/issues/{number}/notes?per_page=100"),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let issue_resp = transport.send(issue_req).await?;
            let issue: GlIssue = Self::parse_json(&host, &issue_resp)?;
            let notes_resp = transport.send(notes_req).await?;
            let notes: Vec<GlNote> = Self::parse_json(&host, &notes_resp)?;
            let body = issue.description.clone().unwrap_or_default();
            Ok(IssueDetail {
                summary: issue.into_summary(),
                body,
                comments: notes
                    .into_iter()
                    .filter(|n| !n.system)
                    .map(GlNote::into_comment)
                    .collect(),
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
            "description": request.body,
            "labels": request.labels.join(","),
        });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/issues", Self::api_project_base(repo)),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let issue: GlIssue = Self::parse_json(&host, &response)?;
            Ok(issue.into_summary())
        })
    }

    pub(crate) fn create_pull_request_comment_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        body: &str,
    ) -> ForgeFuture<ForgeComment> {
        let payload = serde_json::json!({ "body": body });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!(
                "{}/merge_requests/{number}/notes",
                Self::api_project_base(repo)
            ),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let note: GlNote = Self::parse_json(&host, &response)?;
            Ok(note.into_comment())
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
            url: format!("{}/issues/{number}/notes", Self::api_project_base(repo)),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let note: GlNote = Self::parse_json(&host, &response)?;
            Ok(note.into_comment())
        })
    }

    pub(crate) fn list_mentionable_users_impl(
        &self,
        repo: &ForgeRepoRef,
    ) -> ForgeFuture<Vec<ForgeUser>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{}/users?per_page=100", Self::api_project_base(repo)),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let users: Vec<GlUser> = Self::parse_json(&host, &response)?;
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
                "{}/pipelines?ref={}&per_page=1",
                Self::api_project_base(repo),
                percent_encode_query(git_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let pipelines: Vec<GlPipelineDetail> = Self::parse_json(&host, &response)?;
            let Some(latest) = pipelines.into_iter().next() else {
                return Ok(CiStatusSummary {
                    state: CiState::Unknown,
                    total_count: 0,
                    passed_count: 0,
                    failed_count: 0,
                    pending_count: 0,
                    target_url: None,
                });
            };
            let state = crate::dto::map_gitlab_ci_state(Some(latest.status.as_str()));
            let (passed, failed, pending) = match state {
                CiState::Success => (1, 0, 0),
                CiState::Failure => (0, 1, 0),
                CiState::Pending => (0, 0, 1),
                CiState::Neutral | CiState::Unknown => (0, 0, 0),
            };
            Ok(CiStatusSummary {
                state,
                total_count: 1,
                passed_count: passed,
                failed_count: failed,
                pending_count: pending,
                target_url: latest.web_url,
            })
        })
    }

    // ---- Clone-less Virtual Workspace / Git Data API ----
}
