use std::collections::HashSet;
use std::sync::Arc;

use githunk_plugin_forge_api::http::{ForgeFuture, ForgeHttpRequest, HttpMethod, map_http_error};
use githunk_plugin_forge_api::{
    AtomicCommitRequest, AtomicCommitResult, AtomicFileAction, ForgeAllCommitsPage, ForgeBranch,
    ForgeCommit, ForgeCompareFile, ForgeError, ForgeProvider, ForgeRepoRef, ForgeRepositorySummary,
    ForgeTag, ForgeTreeEntry, ForgeTreeEntryKind, percent_encode_query,
};
use serde::{Deserialize, Serialize};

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

    pub(crate) fn list_all_commits_impl(
        &self,
        repo: &ForgeRepoRef,
        cursor: Option<&str>,
        per_page: u32,
    ) -> ForgeFuture<ForgeAllCommitsPage> {
        if !self.has_token(&repo.host) {
            return Box::pin(async {
                Err(ForgeError::Unsupported(
                    "GitHub GraphQL API requires authentication".into(),
                ))
            });
        }

        const MAX_GRAPHQL_BRANCHES: usize = 30;
        let per_branch = if per_page == 0 {
            20
        } else {
            (per_page / 3).clamp(10, 30)
        };

        let (query_str, variables) = match cursor {
            None => {
                let query = r#"
query($owner: String!, $name: String!, $branchLimit: Int!, $perBranch: Int!) {
  repository(owner: $owner, name: $name) {
    refs(refPrefix: "refs/heads/", first: $branchLimit, orderBy: { field: TAG_COMMIT_DATE, direction: DESC }) {
      nodes {
        name
        target {
          ... on Commit {
            history(first: $perBranch) {
              pageInfo {
                hasNextPage
                endCursor
              }
              nodes {
                oid
                message
                authoredDate
                author {
                  name
                  email
                }
                parents(first: 10) {
                  nodes {
                    oid
                  }
                }
              }
            }
          }
        }
      }
    }
  }
}
"#;
                let vars = serde_json::json!({
                    "owner": repo.namespace,
                    "name": repo.name,
                    "branchLimit": MAX_GRAPHQL_BRANCHES,
                    "perBranch": per_branch,
                });
                (query.to_owned(), vars)
            }
            Some(raw_cursor) => {
                let cursors: Vec<GhGraphQlBranchCursor> = match serde_json::from_str(raw_cursor) {
                    Ok(parsed) => parsed,
                    Err(err) => {
                        return Box::pin(async move {
                            Err(ForgeError::Protocol(format!(
                                "invalid GitHub GraphQL cursor: {err}"
                            )))
                        });
                    }
                };
                if cursors.is_empty() {
                    return Box::pin(async {
                        Ok(ForgeAllCommitsPage {
                            commits: Vec::new(),
                            next_cursor: None,
                        })
                    });
                }
                let mut var_defs = String::from("$owner: String!, $name: String!, $perBranch: Int!");
                let mut fields = String::new();
                let mut vars_map = serde_json::Map::new();
                vars_map.insert("owner".into(), serde_json::Value::String(repo.namespace.clone()));
                vars_map.insert("name".into(), serde_json::Value::String(repo.name.clone()));
                vars_map.insert("perBranch".into(), serde_json::Value::from(per_branch));

                for (idx, item) in cursors.into_iter().take(MAX_GRAPHQL_BRANCHES).enumerate() {
                    var_defs.push_str(&format!(", $q{idx}: String!, $c{idx}: String!"));
                    fields.push_str(&format!(
                        "r{idx}: ref(qualifiedName: $q{idx}) {{ name target {{ ... on Commit {{ history(first: $perBranch, after: $c{idx}) {{ pageInfo {{ hasNextPage endCursor }} nodes {{ oid message authoredDate author {{ name email }} parents(first: 10) {{ nodes {{ oid }} }} }} }} }} }} }}\n"
                    ));
                    vars_map.insert(
                        format!("q{idx}"),
                        serde_json::Value::String(format!("refs/heads/{}", item.branch)),
                    );
                    vars_map.insert(format!("c{idx}"), serde_json::Value::String(item.after));
                }
                let query = format!(
                    "query({var_defs}) {{ repository(owner: $owner, name: $name) {{ {fields} }} }}"
                );
                (query, serde_json::Value::Object(vars_map))
            }
        };

        let payload = serde_json::json!({
            "query": query_str,
            "variables": variables,
        });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: Self::graphql_base_url(&repo.host),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let is_initial = cursor.is_none();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let parsed: GhGraphQlEnvelope = Self::parse_json(&host, &response)?;
            let Some(data) = parsed.data else {
                let msg = parsed
                    .errors
                    .into_iter()
                    .map(|e| e.message)
                    .collect::<Vec<_>>()
                    .join("; ");
                return Err(ForgeError::Protocol(if msg.is_empty() {
                    "GitHub GraphQL response missing data".into()
                } else {
                    format!("GitHub GraphQL error: {msg}")
                }));
            };
            let Some(repo_val) = data.repository else {
                return Err(ForgeError::NotFound("repository not found".into()));
            };

            let ref_nodes: Vec<GhGraphQlRefNode> = if is_initial {
                serde_json::from_value::<GhGraphQlInitialRepo>(repo_val)
                    .map_err(|err| {
                        ForgeError::Protocol(format!("invalid GitHub GraphQL refs payload: {err}"))
                    })?
                    .refs
                    .nodes
            } else {
                let map = repo_val.as_object().ok_or_else(|| {
                    ForgeError::Protocol("invalid GitHub GraphQL alias map".into())
                })?;
                let mut nodes = Vec::new();
                for val in map.values() {
                    if val.is_null() {
                        continue;
                    }
                    if let Ok(node) = serde_json::from_value::<GhGraphQlRefNode>(val.clone()) {
                        nodes.push(node);
                    }
                }
                nodes
            };

            let mut commits = Vec::new();
            let mut seen_shas = HashSet::new();
            let mut next_cursors = Vec::new();

            for ref_node in ref_nodes {
                let Some(target) = ref_node.target else {
                    continue;
                };
                let Some(history) = target.history else {
                    continue;
                };
                for node in history.nodes {
                    if seen_shas.insert(node.oid.clone()) {
                        commits.push(ForgeCommit {
                            sha: node.oid,
                            message: node.message,
                            author_name: node
                                .author
                                .as_ref()
                                .and_then(|a| a.name.clone())
                                .unwrap_or_default(),
                            author_email: node
                                .author
                                .as_ref()
                                .and_then(|a| a.email.clone())
                                .unwrap_or_default(),
                            timestamp: node.authored_date,
                            parents: node.parents.nodes.into_iter().map(|p| p.oid).collect(),
                        });
                    }
                }
                if history.page_info.has_next_page
                    && let Some(end_cursor) = history.page_info.end_cursor
                    && !end_cursor.is_empty()
                {
                    next_cursors.push(GhGraphQlBranchCursor {
                        branch: ref_node.name,
                        after: end_cursor,
                    });
                }
            }

            let next_cursor = if next_cursors.is_empty() {
                None
            } else {
                serde_json::to_string(&next_cursors).ok()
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

#[derive(Clone, Debug, Serialize, Deserialize)]
struct GhGraphQlBranchCursor {
    branch: String,
    after: String,
}

#[derive(Deserialize)]
struct GhGraphQlEnvelope {
    data: Option<GhGraphQlData>,
    #[serde(default)]
    errors: Vec<GhGraphQlError>,
}

#[derive(Deserialize)]
struct GhGraphQlError {
    message: String,
}

#[derive(Deserialize)]
struct GhGraphQlData {
    repository: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct GhGraphQlInitialRepo {
    refs: GhGraphQlRefsConnection,
}

#[derive(Deserialize)]
struct GhGraphQlRefsConnection {
    #[serde(default)]
    nodes: Vec<GhGraphQlRefNode>,
}

#[derive(Deserialize)]
struct GhGraphQlRefNode {
    name: String,
    target: Option<GhGraphQlCommitTarget>,
}

#[derive(Deserialize)]
struct GhGraphQlCommitTarget {
    history: Option<GhGraphQlHistoryConnection>,
}

#[derive(Deserialize)]
struct GhGraphQlHistoryConnection {
    #[serde(rename = "pageInfo")]
    page_info: GhGraphQlPageInfo,
    #[serde(default)]
    nodes: Vec<GhGraphQlCommitNode>,
}

#[derive(Deserialize)]
struct GhGraphQlPageInfo {
    #[serde(rename = "hasNextPage")]
    has_next_page: bool,
    #[serde(rename = "endCursor")]
    end_cursor: Option<String>,
}

#[derive(Deserialize)]
struct GhGraphQlCommitNode {
    oid: String,
    message: String,
    #[serde(rename = "authoredDate")]
    authored_date: String,
    author: Option<GhGraphQlAuthor>,
    #[serde(default)]
    parents: GhGraphQlParentsConnection,
}

#[derive(Deserialize)]
struct GhGraphQlAuthor {
    name: Option<String>,
    email: Option<String>,
}

#[derive(Default, Deserialize)]
struct GhGraphQlParentsConnection {
    #[serde(default)]
    nodes: Vec<GhGraphQlParentNode>,
}

#[derive(Deserialize)]
struct GhGraphQlParentNode {
    oid: String,
}
