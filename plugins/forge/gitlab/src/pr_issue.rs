use std::sync::Arc;

use githunk_plugin_forge_api::http::{ForgeFuture, ForgeHttpRequest, HttpMethod, map_http_error};
use githunk_plugin_forge_api::{
    CiState, CiStatusSummary, CommitAuthorHint, CreateIssueRequest, CreatePrRequest, ForgeComment,
    ForgeRepoRef, ForgeStateFilter, ForgeUser, IssueDetail, IssueSummary, ListIssueQuery,
    ListPrQuery, PrChangedFile, PrCommitSummary, PullRequestDetail, PullRequestSummary,
    ReviewDecision, SubmitReviewRequest, percent_encode_query,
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

    pub(crate) fn list_pull_request_commits_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<Vec<PrCommitSummary>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/merge_requests/{number}/commits?per_page=100",
                Self::api_project_base(repo)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            #[derive(serde::Deserialize)]
            struct GlCommit {
                id: String,
                #[serde(default)]
                short_id: String,
                #[serde(default)]
                title: String,
                #[serde(default)]
                message: String,
                #[serde(default)]
                author_name: String,
                #[serde(default)]
                authored_date: String,
                #[serde(default)]
                web_url: Option<String>,
            }
            let response = transport.send(http_req).await?;
            let items: Vec<GlCommit> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|c| {
                    let short_sha = if c.short_id.is_empty() {
                        c.id.chars().take(7).collect()
                    } else {
                        c.short_id
                    };
                    let body = c
                        .message
                        .split_once('\n')
                        .map(|(_, rest)| rest.trim().to_owned())
                        .filter(|s| !s.is_empty());
                    PrCommitSummary {
                        sha: c.id,
                        short_sha,
                        subject: c.title,
                        body,
                        author: ForgeUser {
                            login: c.author_name,
                            display_name: None,
                            avatar_url: None,
                        },
                        authored_at: c.authored_date,
                        html_url: c.web_url,
                    }
                })
                .collect())
        })
    }

    pub(crate) fn get_commit_changed_files_impl(
        &self,
        repo: &ForgeRepoRef,
        sha: &str,
    ) -> ForgeFuture<Vec<PrChangedFile>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repository/commits/{sha}/diff?per_page=100",
                Self::api_project_base(repo)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            #[derive(serde::Deserialize)]
            struct GlCommitDiff {
                new_path: String,
                #[serde(default)]
                old_path: String,
                #[serde(default)]
                new_file: bool,
                #[serde(default)]
                deleted_file: bool,
                #[serde(default)]
                renamed_file: bool,
                #[serde(default)]
                diff: String,
            }
            let response = transport.send(http_req).await?;
            let items: Vec<GlCommitDiff> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|d| {
                    let status = if d.new_file {
                        "added"
                    } else if d.deleted_file {
                        "removed"
                    } else if d.renamed_file {
                        "renamed"
                    } else {
                        "modified"
                    };
                    let mut additions = 0u32;
                    let mut deletions = 0u32;
                    for line in d.diff.lines() {
                        if line.starts_with('+') && !line.starts_with("+++") {
                            additions += 1;
                        } else if line.starts_with('-') && !line.starts_with("---") {
                            deletions += 1;
                        }
                    }
                    let previous_path =
                        (!d.old_path.is_empty() && d.old_path != d.new_path).then_some(d.old_path);
                    PrChangedFile {
                        path: d.new_path,
                        previous_path,
                        status: status.to_owned(),
                        additions,
                        deletions,
                        patch: (!d.diff.is_empty()).then_some(d.diff),
                        blob_sha: None,
                        viewed: false,
                    }
                })
                .collect())
        })
    }

    pub(crate) fn list_recent_commit_authors_impl(
        &self,
        repo: &ForgeRepoRef,
    ) -> ForgeFuture<Vec<CommitAuthorHint>> {
        let project_base = Self::api_project_base(repo);
        let commits_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{project_base}/repository/commits?per_page=100"),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let users_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{project_base}/users?per_page=100"),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            #[derive(serde::Deserialize)]
            struct GlAuthorCommit {
                id: String,
                #[serde(default)]
                author_name: String,
                #[serde(default)]
                author_email: String,
            }
            let commits_resp = transport.send(commits_req).await?;
            let commits: Vec<GlAuthorCommit> = Self::parse_json(&host, &commits_resp)?;
            let users: Vec<GlUser> = match transport.send(users_req).await {
                Ok(resp) => Self::parse_json(&host, &resp).unwrap_or_default(),
                Err(_) => Vec::new(),
            };
            let mut by_key: std::collections::HashMap<String, ForgeUser> =
                std::collections::HashMap::new();
            for gl_user in users {
                let user: ForgeUser = gl_user.into();
                let login_key = user.login.trim().to_ascii_lowercase();
                if !login_key.is_empty() {
                    by_key.entry(login_key).or_insert_with(|| user.clone());
                }
                if let Some(name) = user.display_name.as_deref() {
                    let name_key = name.trim().to_ascii_lowercase();
                    if !name_key.is_empty() {
                        by_key.entry(name_key).or_insert_with(|| user.clone());
                    }
                }
            }
            let mut hints = Vec::new();
            for commit in commits {
                let key = commit.author_name.trim().to_ascii_lowercase();
                if let Some(user) = by_key.get(&key) {
                    hints.push(CommitAuthorHint {
                        sha: commit.id,
                        email: commit.author_email,
                        user: user.clone(),
                    });
                }
            }
            Ok(hints)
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
