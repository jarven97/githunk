use std::sync::Arc;

use githunk_plugin_forge_api::http::{ForgeFuture, ForgeHttpRequest, HttpMethod, map_http_error};
use githunk_plugin_forge_api::{
    AtomicCommitRequest, AtomicCommitResult, AtomicFileAction, ForgeBranch, ForgeCommit,
    ForgeCompareFile, ForgeError, ForgeRepoRef, ForgeRepositorySummary, ForgeTag, ForgeTreeEntry,
    ForgeTreeEntryKind, percent_encode_query,
};

use crate::GitHubForgeProvider;
use crate::dto::{
    GhBranch, GhCommitCreated, GhCommitItem, GhCompareResponse, GhRepo, GhShaResponse, GhTag,
    GhTreeResponse,
};

impl GitHubForgeProvider {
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
                "{}/user/repos?sort=updated&page={page}&per_page={per_page}",
                Self::api_base_url(host)
            ),
            headers: self.build_headers(host, false),
            body: None,
        };
        let host_owned = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GhRepo> = Self::parse_json(&host_owned, &response)?;
            Ok(items
                .into_iter()
                .map(|r| r.into_summary(&host_owned))
                .collect())
        })
    }

    pub(crate) fn get_repository_impl(
        &self,
        repo: &ForgeRepoRef,
    ) -> ForgeFuture<ForgeRepositorySummary> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}",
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
            let item: GhRepo = Self::parse_json(&host, &response)?;
            Ok(item.into_summary(&host))
        })
    }

    pub(crate) fn list_branches_impl(&self, repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeBranch>> {
        const PER_PAGE: usize = 100;
        const MAX_PAGES: u32 = 10;
        let base_url = format!(
            "{}/repos/{}/{}/branches",
            Self::api_base_url(&repo.host),
            repo.namespace,
            repo.name
        );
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
                let items: Vec<GhBranch> = Self::parse_json(&host, &response)?;
                let count = items.len();
                all.extend(items.into_iter().map(|b| ForgeBranch {
                    name: b.name,
                    commit_sha: b.commit.sha,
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
        let base_url = format!(
            "{}/repos/{}/{}/tags",
            Self::api_base_url(&repo.host),
            repo.namespace,
            repo.name
        );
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
                let items: Vec<GhTag> = Self::parse_json(&host, &response)?;
                let count = items.len();
                all.extend(items.into_iter().map(|t| ForgeTag {
                    name: t.name,
                    commit_sha: t.commit.sha,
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
                "{}/repos/{}/{}/commits?sha={}&page={page}&per_page={per_page}",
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
            let items: Vec<GhCommitItem> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|c| ForgeCommit {
                    sha: c.sha,
                    message: c.commit.message,
                    author_name: c.commit.author.name,
                    author_email: c.commit.author.email,
                    timestamp: c.commit.author.date,
                    parents: c.parents.into_iter().map(|p| p.sha).collect(),
                })
                .collect())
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
                "{}/repos/{}/{}/git/trees/{}?recursive=1",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name,
                percent_encode_query(tree_sha_or_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let parsed: GhTreeResponse = Self::parse_json(&host, &response)?;
            Ok(parsed
                .tree
                .into_iter()
                .map(|e| ForgeTreeEntry {
                    path: e.path,
                    kind: match e.kind.as_str() {
                        "tree" => ForgeTreeEntryKind::Tree,
                        "commit" => ForgeTreeEntryKind::Submodule,
                        _ => ForgeTreeEntryKind::Blob,
                    },
                    sha: e.sha,
                    size: e.size,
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
        let mut headers = self.build_headers(&repo.host, false);
        for (k, v) in &mut headers {
            if k == "Accept" {
                *v = "application/vnd.github.raw+json".into();
            }
        }
        let encoded_path = path
            .split('/')
            .map(percent_encode_query)
            .collect::<Vec<_>>()
            .join("/");
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}/contents/{encoded_path}?ref={}",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name,
                percent_encode_query(git_ref)
            ),
            headers,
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
                "{}/repos/{}/{}/compare/{}...{}",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name,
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
            let parsed: GhCompareResponse = Self::parse_json(&host, &response)?;
            Ok(parsed
                .files
                .into_iter()
                .map(|f| ForgeCompareFile {
                    path: f.filename,
                    previous_path: f.previous_filename,
                    status: f.status,
                    additions: f.additions,
                    deletions: f.deletions,
                    patch: f.patch,
                })
                .collect())
        })
    }

    pub(crate) fn commit_files_atomic_impl(
        &self,
        repo: &ForgeRepoRef,
        request: AtomicCommitRequest,
    ) -> ForgeFuture<AtomicCommitResult> {
        let base = Self::api_base_url(&repo.host);
        let owner = repo.namespace.clone();
        let name = repo.name.clone();
        let host = repo.host.clone();
        let headers_json = self.build_headers(&repo.host, true);
        let transport = Arc::clone(&self.transport);

        Box::pin(async move {
            let mut tree_entries = Vec::with_capacity(request.actions.len());
            for action in request.actions {
                match action {
                    AtomicFileAction::Create { path, content }
                    | AtomicFileAction::Update { path, content } => {
                        let blob_req = ForgeHttpRequest {
                            method: HttpMethod::Post,
                            url: format!("{base}/repos/{owner}/{name}/git/blobs"),
                            headers: headers_json.clone(),
                            body: Some(
                                serde_json::json!({
                                    "content": content,
                                    "encoding": "utf-8",
                                })
                                .to_string(),
                            ),
                        };
                        let blob_resp = transport.send(blob_req).await?;
                        let blob: GhShaResponse = Self::parse_json(&host, &blob_resp)?;
                        tree_entries.push(serde_json::json!({
                            "path": path,
                            "mode": "100644",
                            "type": "blob",
                            "sha": blob.sha,
                        }));
                    }
                    AtomicFileAction::Delete { path } => {
                        tree_entries.push(serde_json::json!({
                            "path": path,
                            "mode": "100644",
                            "type": "blob",
                            "sha": serde_json::Value::Null,
                        }));
                    }
                }
            }

            let tree_req = ForgeHttpRequest {
                method: HttpMethod::Post,
                url: format!("{base}/repos/{owner}/{name}/git/trees"),
                headers: headers_json.clone(),
                body: Some(
                    serde_json::json!({
                        "base_tree": request.expected_parent_sha,
                        "tree": tree_entries,
                    })
                    .to_string(),
                ),
            };
            let tree_resp = transport.send(tree_req).await?;
            let tree: GhShaResponse = Self::parse_json(&host, &tree_resp)?;

            let commit_req = ForgeHttpRequest {
                method: HttpMethod::Post,
                url: format!("{base}/repos/{owner}/{name}/git/commits"),
                headers: headers_json.clone(),
                body: Some(
                    serde_json::json!({
                        "message": request.message,
                        "tree": tree.sha,
                        "parents": [request.expected_parent_sha],
                    })
                    .to_string(),
                ),
            };
            let commit_resp = transport.send(commit_req).await?;
            let commit: GhCommitCreated = Self::parse_json(&host, &commit_resp)?;

            let ref_req = ForgeHttpRequest {
                method: HttpMethod::Patch,
                url: format!(
                    "{base}/repos/{owner}/{name}/git/refs/heads/{}",
                    percent_encode_query(&request.branch)
                ),
                headers: headers_json,
                body: Some(
                    serde_json::json!({
                        "sha": commit.sha,
                        "force": false,
                    })
                    .to_string(),
                ),
            };
            let ref_resp = transport.send(ref_req).await?;
            if ref_resp.status == 422 || ref_resp.status == 409 {
                return Err(ForgeError::Conflict(format!(
                    "non-fast-forward update rejected on branch '{}': {}",
                    request.branch,
                    ref_resp.body.trim()
                )));
            }
            if !(200..300).contains(&ref_resp.status) {
                return Err(map_http_error(&host, &ref_resp));
            }

            Ok(AtomicCommitResult {
                commit_sha: commit.sha,
                tree_sha: Some(tree.sha),
                web_url: commit.html_url,
            })
        })
    }
}
