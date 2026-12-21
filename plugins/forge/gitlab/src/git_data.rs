use std::sync::Arc;

use githunk_plugin_forge_api::http::{ForgeFuture, ForgeHttpRequest, HttpMethod, map_http_error};
use githunk_plugin_forge_api::{
    AtomicCommitRequest, AtomicCommitResult, AtomicFileAction, ForgeAllCommitsPage, ForgeBranch,
    ForgeCommit, ForgeCompareFile, ForgeError, ForgeRepoRef, ForgeRepositorySummary, ForgeTag,
    ForgeTreeEntry, ForgeTreeEntryKind, percent_encode_query,
};

use crate::GitLabForgeProvider;
use crate::dto::{
    GlBranch, GlCommitCreated, GlCommitItem, GlCompareResponse, GlProject, GlTag, GlTreeItem,
};

impl GitLabForgeProvider {
    pub(crate) fn list_user_repositories_impl(
        &self,
        host: &str,
        page: u32,
        per_page: u32,
    ) -> ForgeFuture<Vec<ForgeRepositorySummary>> {
        let page = page.max(1);
        let per_page = if per_page == 0 { 30 } else { per_page.min(100) };
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/projects?membership=true&order_by=last_activity_at&page={page}&per_page={per_page}",
                Self::api_v4_base(host)
            ),
            headers: self.build_headers(host, false),
            body: None,
        };
        let host_owned = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GlProject> = Self::parse_json(&host_owned, &response)?;
            Ok(items
                .into_iter()
                .map(|p| p.into_summary(&host_owned))
                .collect())
        })
    }

    pub(crate) fn get_repository_impl(
        &self,
        repo: &ForgeRepoRef,
    ) -> ForgeFuture<ForgeRepositorySummary> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: Self::api_project_base(repo),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let item: GlProject = Self::parse_json(&host, &response)?;
            Ok(item.into_summary(&host))
        })
    }

    pub(crate) fn list_branches_impl(&self, repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeBranch>> {
        const PER_PAGE: usize = 100;
        const MAX_PAGES: u32 = 10;
        let base_url = format!("{}/repository/branches", Self::api_project_base(repo));
        let headers = self.build_headers(&repo.host, false);
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let mut all = Vec::new();
            for page in 1..=MAX_PAGES {
                let http_req = ForgeHttpRequest {
                    method: HttpMethod::Get,
                    url: format!("{base_url}?per_page={PER_PAGE}&page={page}"),
                    headers: headers.clone(),
                    body: None,
                };
                let response = transport.send(http_req).await?;
                let items: Vec<GlBranch> = Self::parse_json(&host, &response)?;
                let count = items.len();
                all.extend(items.into_iter().map(|b| ForgeBranch {
                    name: b.name,
                    commit_sha: b.commit.id,
                    is_protected: b.protected,
                }));
                if count < PER_PAGE {
                    break;
                }
            }
            Ok(all)
        })
    }

    pub(crate) fn list_tags_impl(&self, repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeTag>> {
        const PER_PAGE: usize = 100;
        const MAX_PAGES: u32 = 10;
        let base_url = format!("{}/repository/tags", Self::api_project_base(repo));
        let headers = self.build_headers(&repo.host, false);
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let mut all = Vec::new();
            for page in 1..=MAX_PAGES {
                let http_req = ForgeHttpRequest {
                    method: HttpMethod::Get,
                    url: format!("{base_url}?per_page={PER_PAGE}&page={page}"),
                    headers: headers.clone(),
                    body: None,
                };
                let response = transport.send(http_req).await?;
                let items: Vec<GlTag> = Self::parse_json(&host, &response)?;
                let count = items.len();
                all.extend(items.into_iter().map(|t| ForgeTag {
                    name: t.name,
                    commit_sha: t.commit.id,
                }));
                if count < PER_PAGE {
                    break;
                }
            }
            Ok(all)
        })
    }

    pub(crate) fn list_commits_impl(
        &self,
        repo: &ForgeRepoRef,
        git_ref: &str,
        page: u32,
        per_page: u32,
    ) -> ForgeFuture<Vec<ForgeCommit>> {
        let page = page.max(1);
        let per_page = if per_page == 0 { 30 } else { per_page.min(100) };
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repository/commits?ref_name={}&page={page}&per_page={per_page}",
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
            let items: Vec<GlCommitItem> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|c| ForgeCommit {
                    sha: c.id,
                    message: c.message,
                    author_name: c.author_name,
                    author_email: c.author_email,
                    timestamp: c.authored_date,
                    parents: c.parent_ids,
                })
                .collect())
        })
    }

    pub(crate) fn list_all_commits_impl(
        &self,
        repo: &ForgeRepoRef,
        cursor: Option<&str>,
        per_page: u32,
    ) -> ForgeFuture<ForgeAllCommitsPage> {
        let per_page = if per_page == 0 { 50 } else { per_page.min(100) };
        let url = match cursor {
            None => format!(
                "{}/repository/commits?all=true&pagination=keyset&per_page={per_page}",
                Self::api_project_base(repo)
            ),
            Some(next_url) => {
                if !is_same_host_https_url(next_url, &repo.host) {
                    return Box::pin(async {
                        Err(ForgeError::Protocol(
                            "GitLab keyset cursor URL does not match repository host".into(),
                        ))
                    });
                }
                next_url.to_owned()
            }
        };
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url,
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GlCommitItem> = Self::parse_json(&host, &response)?;
            let commits: Vec<ForgeCommit> = items
                .into_iter()
                .map(|c| ForgeCommit {
                    sha: c.id,
                    message: c.message,
                    author_name: c.author_name,
                    author_email: c.author_email,
                    timestamp: c.authored_date,
                    parents: c.parent_ids,
                })
                .collect();
            let next_cursor = if commits.is_empty() {
                None
            } else {
                response
                    .next_link_url()
                    .filter(|link| is_same_host_https_url(link, &host))
            };
            Ok(ForgeAllCommitsPage {
                commits,
                next_cursor,
            })
        })
    }

    pub(crate) fn get_tree_impl(
        &self,
        repo: &ForgeRepoRef,
        tree_sha_or_ref: &str,
    ) -> ForgeFuture<Vec<ForgeTreeEntry>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repository/tree?ref={}&recursive=true&per_page=100",
                Self::api_project_base(repo),
                percent_encode_query(tree_sha_or_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GlTreeItem> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|e| ForgeTreeEntry {
                    path: e.path,
                    kind: match e.kind.as_str() {
                        "tree" => ForgeTreeEntryKind::Tree,
                        "commit" => ForgeTreeEntryKind::Submodule,
                        _ => ForgeTreeEntryKind::Blob,
                    },
                    sha: e.id,
                    size: None,
                    mode: e.mode,
                })
                .collect())
        })
    }

    pub(crate) fn get_blob_impl(
        &self,
        repo: &ForgeRepoRef,
        path: &str,
        git_ref: &str,
    ) -> ForgeFuture<String> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repository/files/{}/raw?ref={}",
                Self::api_project_base(repo),
                percent_encode_query(path),
                percent_encode_query(git_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            if !(200..300).contains(&response.status) {
                return Err(map_http_error(&host, &response));
            }
            Ok(response.body)
        })
    }

    pub(crate) fn compare_commits_impl(
        &self,
        repo: &ForgeRepoRef,
        base: &str,
        head: &str,
    ) -> ForgeFuture<Vec<ForgeCompareFile>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repository/compare?from={}&to={}",
                Self::api_project_base(repo),
                percent_encode_query(base),
                percent_encode_query(head)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let parsed: GlCompareResponse = Self::parse_json(&host, &response)?;
            Ok(parsed
                .diffs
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
                    ForgeCompareFile {
                        path: d.new_path,
                        previous_path: d.renamed_file.then_some(d.old_path),
                        status: status.to_owned(),
                        additions: 0,
                        deletions: 0,
                        patch: Some(d.diff),
                    }
                })
                .collect())
        })
    }

    pub(crate) fn commit_files_atomic_impl(
        &self,
        repo: &ForgeRepoRef,
        request: AtomicCommitRequest,
    ) -> ForgeFuture<AtomicCommitResult> {
        let actions: Vec<serde_json::Value> = request
            .actions
            .into_iter()
            .map(|action| match action {
                AtomicFileAction::Create { path, content } => serde_json::json!({
                    "action": "create",
                    "file_path": path,
                    "content": content,
                }),
                AtomicFileAction::Update { path, content } => serde_json::json!({
                    "action": "update",
                    "file_path": path,
                    "content": content,
                    "last_commit_id": request.expected_parent_sha,
                }),
                AtomicFileAction::Delete { path } => serde_json::json!({
                    "action": "delete",
                    "file_path": path,
                    "last_commit_id": request.expected_parent_sha,
                }),
            })
            .collect();
        let payload = serde_json::json!({
            "branch": request.branch,
            "commit_message": request.message,
            "actions": actions,
        });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/repository/commits", Self::api_project_base(repo)),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let branch = request.branch;
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            if response.status == 409
                || (response.status == 400
                    && (response.body.contains("last_commit_id")
                        || response.body.contains("changed since")))
            {
                return Err(ForgeError::Conflict(format!(
                    "branch '{branch}' diverged on remote: {}",
                    response.body.trim()
                )));
            }
            let created: GlCommitCreated = Self::parse_json(&host, &response)?;
            Ok(AtomicCommitResult {
                commit_sha: created.id,
                tree_sha: None,
                web_url: created.web_url,
            })
        })
    }
}

/// Verifies that a `Link: rel="next"` cursor URL uses `https://` and targets
/// the exact same host as the repository to prevent credential leakage / SSRF.
fn is_same_host_https_url(url: &str, expected_host: &str) -> bool {
    let trimmed = url.trim();
    let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host_only = authority
        .split_once(':')
        .map(|(h, _)| h)
        .unwrap_or(authority);
    let expected_host_only = expected_host
        .trim()
        .split_once(':')
        .map(|(h, _)| h)
        .unwrap_or(expected_host.trim());
    host_only.eq_ignore_ascii_case(expected_host_only)
}
