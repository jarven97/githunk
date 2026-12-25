use std::collections::HashMap;
use std::sync::Arc;

use githunk_plugin_forge_api::http::{ForgeFuture, ForgeHttpRequest, HttpMethod, map_http_error};
use githunk_plugin_forge_api::{
    ForgeError, ForgeProvider, ForgeRepoRef, ForgeUser, PrChangedFile, PrCommitSummary, PrDiffSide,
    PrReviewComment, PrReviewData, PrReviewThread, paginate_numbered_pages,
};
use serde::Deserialize;

use crate::GitHubForgeProvider;
use crate::dto::GhUser;

#[derive(Deserialize)]
struct GhPrFile {
    filename: String,
    #[serde(default)]
    previous_filename: Option<String>,
    status: String,
    #[serde(default)]
    additions: u32,
    #[serde(default)]
    deletions: u32,
    #[serde(default)]
    patch: Option<String>,
    #[serde(default)]
    sha: Option<String>,
}

impl From<GhPrFile> for PrChangedFile {
    fn from(f: GhPrFile) -> Self {
        Self {
            path: f.filename,
            previous_path: f.previous_filename,
            status: f.status,
            additions: f.additions,
            deletions: f.deletions,
            patch: f.patch,
            blob_sha: f.sha,
            viewed: false,
        }
    }
}

#[derive(Deserialize)]
struct GhRestReviewComment {
    id: u64,
    #[serde(default)]
    node_id: Option<String>,
    user: GhUser,
    body: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    side: Option<String>,
    #[serde(default)]
    start_side: Option<String>,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    start_line: Option<u32>,
    #[serde(default)]
    original_line: Option<u32>,
    #[serde(default)]
    diff_hunk: String,
    #[serde(default)]
    commit_id: Option<String>,
    #[serde(default)]
    original_commit_id: Option<String>,
    #[serde(default)]
    in_reply_to_id: Option<u64>,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
}

impl GhRestReviewComment {
    fn into_review_comment(self) -> PrReviewComment {
        PrReviewComment {
            id: self.id.to_string(),
            node_id: self.node_id,
            author: self.user.into(),
            body: self.body,
            created_at: self.created_at,
            updated_at: self.updated_at,
            is_pending: false,
            commit_id: self.commit_id,
            original_commit_id: self.original_commit_id,
            in_reply_to_id: self.in_reply_to_id.map(|id| id.to_string()),
        }
    }
}

#[derive(Deserialize)]
struct GqlError {
    message: String,
}

#[derive(Deserialize)]
struct GqlResponse<T> {
    #[serde(default = "Option::default")]
    data: Option<T>,
    #[serde(default)]
    errors: Vec<GqlError>,
}

#[derive(Deserialize)]
struct GqlPrReviewData {
    #[serde(default)]
    repository: Option<GqlRepository>,
}

#[derive(Deserialize)]
struct GqlRepository {
    #[serde(default, rename = "pullRequest")]
    pull_request: Option<GqlPullRequest>,
}

#[derive(Deserialize)]
struct GqlPullRequest {
    id: String,
    #[serde(default)]
    files: Option<GqlNodes<GqlFileViewed>>,
    #[serde(default, rename = "reviewThreads")]
    review_threads: Option<GqlNodes<GqlReviewThread>>,
}

#[derive(Deserialize)]
struct GqlNodes<T> {
    #[serde(default = "Vec::new")]
    nodes: Vec<T>,
}

#[derive(Deserialize)]
struct GqlFileViewed {
    path: String,
    #[serde(default, rename = "viewerViewedState")]
    viewer_viewed_state: Option<String>,
}

#[derive(Deserialize)]
struct GqlReviewThread {
    id: String,
    #[serde(default, rename = "isResolved")]
    is_resolved: bool,
    #[serde(default, rename = "isOutdated")]
    is_outdated: bool,
    #[serde(default, rename = "isCollapsed")]
    is_collapsed: bool,
    path: String,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default, rename = "originalLine")]
    original_line: Option<u32>,
    #[serde(default, rename = "startLine")]
    start_line: Option<u32>,
    #[serde(default, rename = "diffSide")]
    diff_side: Option<String>,
    #[serde(default, rename = "startDiffSide")]
    start_diff_side: Option<String>,
    #[serde(default)]
    comments: Option<GqlNodes<GqlThreadComment>>,
}

#[derive(Deserialize)]
struct GqlAuthor {
    login: String,
    #[serde(default, rename = "avatarUrl")]
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct GqlCommitOid {
    oid: String,
}

#[derive(Deserialize)]
struct GqlThreadComment {
    #[serde(default, rename = "databaseId")]
    database_id: Option<u64>,
    id: String,
    #[serde(default)]
    body: String,
    #[serde(default, rename = "createdAt")]
    created_at: String,
    #[serde(default, rename = "updatedAt")]
    updated_at: String,
    #[serde(default, rename = "diffHunk")]
    diff_hunk: String,
    #[serde(default)]
    author: Option<GqlAuthor>,
    #[serde(default)]
    commit: Option<GqlCommitOid>,
    #[serde(default, rename = "originalCommit")]
    original_commit: Option<GqlCommitOid>,
}

const PR_REVIEW_DATA_QUERY: &str = r#"
query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      id
      files(first: 100) {
        nodes {
          path
          viewerViewedState
        }
      }
      reviewThreads(first: 100) {
        nodes {
          id
          isResolved
          isOutdated
          isCollapsed
          path
          line
          originalLine
          startLine
          diffSide
          startDiffSide
          comments(first: 50) {
            nodes {
              databaseId
              id
              body
              createdAt
              updatedAt
              diffHunk
              author {
                login
                avatarUrl
              }
              commit { oid }
              originalCommit { oid }
            }
          }
        }
      }
    }
  }
}
"#;

const RESOLVE_THREAD_MUTATION: &str = r#"
mutation($threadId: ID!) {
  resolveReviewThread(input: { threadId: $threadId }) {
    thread { id isResolved }
  }
}
"#;

const UNRESOLVE_THREAD_MUTATION: &str = r#"
mutation($threadId: ID!) {
  unresolveReviewThread(input: { threadId: $threadId }) {
    thread { id isResolved }
  }
}
"#;

const MARK_FILE_VIEWED_MUTATION: &str = r#"
mutation($prId: ID!, $path: String!) {
  markFileAsViewed(input: { pullRequestId: $prId, path: $path }) {
    pullRequest { id }
  }
}
"#;

const UNMARK_FILE_VIEWED_MUTATION: &str = r#"
mutation($prId: ID!, $path: String!) {
  unmarkFileAsViewed(input: { pullRequestId: $prId, path: $path }) {
    pullRequest { id }
  }
}
"#;

fn group_rest_comments_into_threads(comments: Vec<GhRestReviewComment>) -> Vec<PrReviewThread> {
    let mut threads: Vec<PrReviewThread> = Vec::new();
    let mut index_by_root: HashMap<u64, usize> = HashMap::new();
    let mut pending_replies: Vec<GhRestReviewComment> = Vec::new();

    for comment in comments {
        if comment.in_reply_to_id.is_some() {
            pending_replies.push(comment);
            continue;
        }
        let root_id = comment.id;
        let side = comment
            .side
            .as_deref()
            .map(PrDiffSide::from_github_str)
            .unwrap_or(PrDiffSide::Right);
        let start_side = comment
            .start_side
            .as_deref()
            .map(PrDiffSide::from_github_str);
        let is_outdated = comment.line.is_none() && comment.original_line.is_some();
        let thread = PrReviewThread {
            id: format!("rest:{root_id}"),
            path: comment.path.clone(),
            side,
            line: comment.line,
            start_side,
            start_line: comment.start_line,
            original_line: comment.original_line,
            diff_hunk: comment.diff_hunk.clone(),
            is_resolved: false,
            is_outdated,
            is_collapsed: false,
            comments: vec![comment.into_review_comment()],
        };
        index_by_root.insert(root_id, threads.len());
        threads.push(thread);
    }

    for reply in pending_replies {
        if let Some(root_id) = reply.in_reply_to_id
            && let Some(&ix) = index_by_root.get(&root_id)
        {
            threads[ix].comments.push(reply.into_review_comment());
        }
    }

    threads
}

fn check_graphql_errors(host: &str, errors: &[GqlError]) -> Result<(), ForgeError> {
    if errors.is_empty() {
        return Ok(());
    }
    let msg = errors
        .iter()
        .map(|e| e.message.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    Err(ForgeError::Protocol(format!(
        "GitHub GraphQL error ({host}): {msg}"
    )))
}

impl GitHubForgeProvider {
    pub(crate) fn get_pull_request_review_data_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<PrReviewData> {
        let base = Self::api_base_url(&repo.host);
        let files_base_url = format!(
            "{base}/repos/{}/{}/pulls/{number}/files",
            repo.namespace, repo.name
        );
        let rest_comments_url = format!(
            "{base}/repos/{}/{}/pulls/{number}/comments?per_page=100",
            repo.namespace, repo.name
        );
        let graphql_url = Self::graphql_base_url(&repo.host);
        let headers_get = self.build_headers(&repo.host, false);
        let headers_json = self.build_headers(&repo.host, true);
        let has_token = self.has_token(&repo.host);
        let owner = repo.namespace.clone();
        let name = repo.name.clone();
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);

        Box::pin(async move {
            let mut files: Vec<PrChangedFile> = paginate_numbered_pages(
                &transport,
                "GitHub",
                &host,
                &files_base_url,
                &headers_get,
                100,
                10,
                |f: GhPrFile| PrChangedFile::from(f),
            )
            .await?;

            if has_token {
                let payload = serde_json::json!({
                    "query": PR_REVIEW_DATA_QUERY,
                    "variables": {
                        "owner": owner,
                        "name": name,
                        "number": number,
                    },
                });
                let gql_req = ForgeHttpRequest {
                    method: HttpMethod::Post,
                    url: graphql_url,
                    headers: headers_json,
                    body: Some(payload.to_string()),
                };
                if let Ok(resp) = transport.send(gql_req).await
                    && (200..300).contains(&resp.status)
                    && let Ok(parsed) =
                        serde_json::from_str::<GqlResponse<GqlPrReviewData>>(&resp.body)
                    && parsed.errors.is_empty()
                    && let Some(pr) = parsed
                        .data
                        .and_then(|d| d.repository)
                        .and_then(|r| r.pull_request)
                {
                    if let Some(viewed_nodes) = pr.files {
                        let viewed_map: HashMap<String, bool> = viewed_nodes
                            .nodes
                            .into_iter()
                            .map(|f| {
                                (
                                    f.path,
                                    f.viewer_viewed_state
                                        .as_deref()
                                        .is_some_and(|s| s.eq_ignore_ascii_case("VIEWED")),
                                )
                            })
                            .collect();
                        for file in &mut files {
                            if let Some(&viewed) = viewed_map.get(&file.path) {
                                file.viewed = viewed;
                            }
                        }
                    }

                    let threads = pr
                        .review_threads
                        .map(|conn| {
                            conn.nodes
                                .into_iter()
                                .map(|t| {
                                    let comment_nodes =
                                        t.comments.map(|c| c.nodes).unwrap_or_default();
                                    let diff_hunk = comment_nodes
                                        .first()
                                        .map(|c| c.diff_hunk.clone())
                                        .unwrap_or_default();
                                    let comments = comment_nodes
                                        .into_iter()
                                        .map(|c| {
                                            let id = c
                                                .database_id
                                                .map(|n| n.to_string())
                                                .unwrap_or_else(|| c.id.clone());
                                            let author = c
                                                .author
                                                .map(|a| ForgeUser {
                                                    login: a.login,
                                                    display_name: None,
                                                    avatar_url: a.avatar_url,
                                                })
                                                .unwrap_or_else(|| ForgeUser {
                                                    login: "ghost".into(),
                                                    display_name: None,
                                                    avatar_url: None,
                                                });
                                            PrReviewComment {
                                                id,
                                                node_id: Some(c.id),
                                                author,
                                                body: c.body,
                                                created_at: c.created_at,
                                                updated_at: c.updated_at,
                                                is_pending: false,
                                                commit_id: c.commit.map(|x| x.oid),
                                                original_commit_id: c
                                                    .original_commit
                                                    .map(|x| x.oid),
                                                in_reply_to_id: None,
                                            }
                                        })
                                        .collect();
                                    PrReviewThread {
                                        id: t.id,
                                        path: t.path,
                                        side: t
                                            .diff_side
                                            .as_deref()
                                            .map(PrDiffSide::from_github_str)
                                            .unwrap_or(PrDiffSide::Right),
                                        line: t.line,
                                        start_side: t
                                            .start_diff_side
                                            .as_deref()
                                            .map(PrDiffSide::from_github_str),
                                        start_line: t.start_line,
                                        original_line: t.original_line,
                                        diff_hunk,
                                        is_resolved: t.is_resolved,
                                        is_outdated: t.is_outdated,
                                        is_collapsed: t.is_collapsed,
                                        comments,
                                    }
                                })
                                .collect()
                        })
                        .unwrap_or_default();

                    return Ok(PrReviewData {
                        pr_node_id: Some(pr.id),
                        files,
                        threads,
                        commits: Vec::new(),
                    });
                }
            }

            let comments_req = ForgeHttpRequest {
                method: HttpMethod::Get,
                url: rest_comments_url,
                headers: headers_get,
                body: None,
            };
            let comments_resp = transport.send(comments_req).await?;
            let rest_comments: Vec<GhRestReviewComment> = Self::parse_json(&host, &comments_resp)?;
            Ok(PrReviewData {
                pr_node_id: None,
                files,
                threads: group_rest_comments_into_threads(rest_comments),
                commits: Vec::new(),
            })
        })
    }

    pub(crate) fn list_pull_request_commits_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<Vec<PrCommitSummary>> {
        let req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}/pulls/{number}/commits?per_page=100",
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
            #[derive(Deserialize)]
            struct GhPrCommitAuthor {
                #[serde(default)]
                name: String,
                #[serde(default)]
                date: String,
            }
            #[derive(Deserialize)]
            struct GhPrCommitInner {
                #[serde(default)]
                message: String,
                #[serde(default)]
                author: Option<GhPrCommitAuthor>,
            }
            #[derive(Deserialize)]
            struct GhPrCommit {
                sha: String,
                commit: GhPrCommitInner,
                #[serde(default)]
                author: Option<GhUser>,
                #[serde(default)]
                html_url: Option<String>,
            }
            let resp = transport.send(req).await?;
            let items: Vec<GhPrCommit> = Self::parse_json(&host, &resp)?;
            Ok(items
                .into_iter()
                .map(|c| {
                    let msg = c.commit.message.trim();
                    let (subject, body) = match msg.split_once('\n') {
                        Some((s, rest)) => {
                            let b = rest.trim();
                            (s.trim().to_owned(), (!b.is_empty()).then(|| b.to_owned()))
                        }
                        None => (msg.to_owned(), None),
                    };
                    let short_sha: String = c.sha.chars().take(7).collect();
                    let author = match c.author {
                        Some(user) => user.into(),
                        None => ForgeUser {
                            login: c
                                .commit
                                .author
                                .as_ref()
                                .map(|a| a.name.clone())
                                .unwrap_or_default(),
                            display_name: None,
                            avatar_url: None,
                        },
                    };
                    let authored_at = c.commit.author.map(|a| a.date).unwrap_or_default();
                    PrCommitSummary {
                        sha: c.sha,
                        short_sha,
                        subject,
                        body,
                        author,
                        authored_at,
                        html_url: c.html_url,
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
        let req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}/commits/{sha}",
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
            #[derive(Deserialize)]
            struct GhCommitDetail {
                #[serde(default)]
                files: Vec<GhPrFile>,
            }
            let resp = transport.send(req).await?;
            let detail: GhCommitDetail = Self::parse_json(&host, &resp)?;
            Ok(detail.files.into_iter().map(Into::into).collect())
        })
    }

    pub(crate) fn list_recent_commit_authors_impl(
        &self,
        repo: &ForgeRepoRef,
    ) -> ForgeFuture<Vec<githunk_plugin_forge_api::CommitAuthorHint>> {
        let req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}/commits?per_page=100",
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
            #[derive(Deserialize)]
            struct GhCommitAuthorEmail {
                #[serde(default)]
                email: String,
            }
            #[derive(Deserialize)]
            struct GhCommitMeta {
                #[serde(default)]
                author: Option<GhCommitAuthorEmail>,
            }
            #[derive(Deserialize)]
            struct GhCommitAuthorItem {
                sha: String,
                #[serde(default)]
                commit: Option<GhCommitMeta>,
                #[serde(default)]
                author: Option<GhUser>,
            }
            let resp = transport.send(req).await?;
            let items: Vec<GhCommitAuthorItem> = Self::parse_json(&host, &resp)?;
            Ok(items
                .into_iter()
                .filter_map(|item| {
                    let user = item.author?;
                    let email = item
                        .commit
                        .and_then(|c| c.author)
                        .map(|a| a.email)
                        .unwrap_or_default();
                    Some(githunk_plugin_forge_api::CommitAuthorHint {
                        sha: item.sha,
                        email,
                        user: user.into(),
                    })
                })
                .collect())
        })
    }

    pub(crate) fn reply_to_review_thread_impl(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        root_comment_id: &str,
        body: &str,
    ) -> ForgeFuture<PrReviewComment> {
        let payload = serde_json::json!({ "body": body });
        let req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!(
                "{}/repos/{}/{}/pulls/{number}/comments/{root_comment_id}/replies",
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
            let resp = transport.send(req).await?;
            let comment: GhRestReviewComment = Self::parse_json(&host, &resp)?;
            Ok(comment.into_review_comment())
        })
    }

    pub(crate) fn set_review_thread_resolved_impl(
        &self,
        repo: &ForgeRepoRef,
        _number: u64,
        thread_id: &str,
        resolved: bool,
    ) -> ForgeFuture<()> {
        if !self.has_token(&repo.host) {
            let host = repo.host.clone();
            return Box::pin(async move { Err(ForgeError::Unauthenticated(host)) });
        }
        if thread_id.starts_with("rest:") || thread_id.trim().is_empty() {
            let tid = thread_id.to_owned();
            return Box::pin(async move {
                Err(ForgeError::Unsupported(format!(
                    "resolving review thread requires a GraphQL thread id (got '{tid}')"
                )))
            });
        }
        let query = if resolved {
            RESOLVE_THREAD_MUTATION
        } else {
            UNRESOLVE_THREAD_MUTATION
        };
        let payload = serde_json::json!({
            "query": query,
            "variables": { "threadId": thread_id },
        });
        let req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: Self::graphql_base_url(&repo.host),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let resp = transport.send(req).await?;
            if !(200..300).contains(&resp.status) {
                return Err(map_http_error(&host, &resp));
            }
            let parsed: GqlResponse<serde_json::Value> = Self::parse_json(&host, &resp)?;
            check_graphql_errors(&host, &parsed.errors)
        })
    }

    pub(crate) fn set_pull_request_file_viewed_impl(
        &self,
        repo: &ForgeRepoRef,
        pr_node_id: &str,
        path: &str,
        viewed: bool,
    ) -> ForgeFuture<()> {
        if !self.has_token(&repo.host) {
            let host = repo.host.clone();
            return Box::pin(async move { Err(ForgeError::Unauthenticated(host)) });
        }
        if pr_node_id.trim().is_empty() {
            return Box::pin(async move {
                Err(ForgeError::Unsupported(
                    "marking a file viewed requires a GraphQL pull request node id".into(),
                ))
            });
        }
        let query = if viewed {
            MARK_FILE_VIEWED_MUTATION
        } else {
            UNMARK_FILE_VIEWED_MUTATION
        };
        let payload = serde_json::json!({
            "query": query,
            "variables": { "prId": pr_node_id, "path": path },
        });
        let req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: Self::graphql_base_url(&repo.host),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let resp = transport.send(req).await?;
            if !(200..300).contains(&resp.status) {
                return Err(map_http_error(&host, &resp));
            }
            let parsed: GqlResponse<serde_json::Value> = Self::parse_json(&host, &resp)?;
            check_graphql_errors(&host, &parsed.errors)
        })
    }
}
