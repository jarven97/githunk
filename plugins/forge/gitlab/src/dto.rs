use githunk_plugin_forge_api::{
    CiState, ForgeComment, ForgeItemState, ForgeLabel, ForgeRepoRef, ForgeRepositorySummary,
    ForgeUser, IssueSummary, OAuthTokenSet, PullRequestSummary,
};
use serde::Deserialize;

use crate::GitLabForgeProvider;

#[derive(Deserialize)]
pub(crate) struct GlOAuthTokenResponse {
    pub(crate) access_token: String,
    #[serde(default)]
    pub(crate) refresh_token: Option<String>,
    #[serde(default)]
    pub(crate) token_type: Option<String>,
    #[serde(default)]
    pub(crate) expires_in: Option<u64>,
    #[serde(default)]
    pub(crate) scope: Option<String>,
}

impl GlOAuthTokenResponse {
    pub(crate) fn into_token_set(self) -> OAuthTokenSet {
        OAuthTokenSet {
            access_token: self.access_token,
            refresh_token: self.refresh_token,
            token_type: self.token_type.unwrap_or_else(|| "Bearer".into()),
            scope: self.scope,
            expires_at_unix: self
                .expires_in
                .map(githunk_plugin_forge_api::expires_at_unix_from_ttl),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GlAuthenticatedUser {
    pub(crate) username: String,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) email: Option<String>,
    #[serde(default)]
    pub(crate) public_email: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct GlGroup {
    pub(crate) path: String,
    #[serde(default)]
    pub(crate) full_path: String,
}

#[derive(Deserialize)]
pub(crate) struct GlUser {
    pub(crate) username: String,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) avatar_url: Option<String>,
}

impl From<GlUser> for ForgeUser {
    fn from(u: GlUser) -> Self {
        Self {
            login: u.username,
            display_name: u.name,
            avatar_url: u.avatar_url,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GlPipeline {
    pub(crate) status: String,
}

#[derive(Deserialize)]
pub(crate) struct GlPipelineDetail {
    pub(crate) status: String,
    #[serde(default)]
    pub(crate) web_url: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct GlMergeRequest {
    pub(crate) iid: u64,
    pub(crate) title: String,
    pub(crate) state: String,
    #[serde(default)]
    pub(crate) draft: bool,
    #[serde(default)]
    pub(crate) description: Option<String>,
    #[serde(default)]
    pub(crate) detailed_merge_status: Option<String>,
    #[serde(default)]
    pub(crate) sha: Option<String>,
    pub(crate) author: GlUser,
    pub(crate) source_branch: String,
    pub(crate) target_branch: String,
    pub(crate) web_url: String,
    #[serde(default)]
    pub(crate) labels: Vec<String>,
    #[serde(default)]
    pub(crate) user_notes_count: u32,
    #[serde(default)]
    pub(crate) head_pipeline: Option<GlPipeline>,
    #[serde(default)]
    pub(crate) created_at: String,
    #[serde(default)]
    pub(crate) updated_at: String,
}

pub(crate) fn map_gitlab_ci_state(status: Option<&str>) -> CiState {
    match status {
        Some("success") => CiState::Success,
        Some("failed") => CiState::Failure,
        Some("running" | "pending" | "created") => CiState::Pending,
        Some("canceled" | "skipped") => CiState::Neutral,
        _ => CiState::Unknown,
    }
}

impl GlMergeRequest {
    pub(crate) fn into_summary(self) -> PullRequestSummary {
        let state = match self.state.to_ascii_lowercase().as_str() {
            "opened" | "open" => ForgeItemState::Open,
            "merged" => ForgeItemState::Merged,
            _ => ForgeItemState::Closed,
        };
        let ci_state = map_gitlab_ci_state(self.head_pipeline.as_ref().map(|p| p.status.as_str()));
        PullRequestSummary {
            number: self.iid,
            title: self.title,
            state,
            is_draft: self.draft,
            author: self.author.into(),
            source_branch: self.source_branch,
            target_branch: self.target_branch,
            url: self.web_url,
            labels: self
                .labels
                .into_iter()
                .map(|name| ForgeLabel { name, color: None })
                .collect(),
            ci_state,
            comments_count: self.user_notes_count,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GlIssue {
    pub(crate) iid: u64,
    pub(crate) title: String,
    pub(crate) state: String,
    #[serde(default)]
    pub(crate) description: Option<String>,
    pub(crate) author: GlUser,
    #[serde(default)]
    pub(crate) labels: Vec<String>,
    #[serde(default)]
    pub(crate) assignees: Vec<GlUser>,
    pub(crate) web_url: String,
    #[serde(default)]
    pub(crate) user_notes_count: u32,
    #[serde(default)]
    pub(crate) created_at: String,
    #[serde(default)]
    pub(crate) updated_at: String,
}

impl GlIssue {
    pub(crate) fn into_summary(self) -> IssueSummary {
        let state = if self.state.eq_ignore_ascii_case("opened")
            || self.state.eq_ignore_ascii_case("open")
        {
            ForgeItemState::Open
        } else {
            ForgeItemState::Closed
        };
        IssueSummary {
            number: self.iid,
            title: self.title,
            state,
            author: self.author.into(),
            labels: self
                .labels
                .into_iter()
                .map(|name| ForgeLabel { name, color: None })
                .collect(),
            assignees: self.assignees.into_iter().map(Into::into).collect(),
            url: self.web_url,
            comments_count: self.user_notes_count,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GlNote {
    pub(crate) id: u64,
    pub(crate) author: GlUser,
    pub(crate) body: String,
    #[serde(default)]
    pub(crate) system: bool,
    #[serde(default)]
    pub(crate) created_at: String,
}

impl GlNote {
    pub(crate) fn into_comment(self) -> ForgeComment {
        ForgeComment {
            id: self.id.to_string(),
            author: self.author.into(),
            body: self.body,
            path: None,
            line: None,
            created_at: self.created_at,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GlProject {
    pub(crate) path_with_namespace: String,
    #[serde(default)]
    pub(crate) default_branch: Option<String>,
    #[serde(default)]
    pub(crate) visibility: Option<String>,
    #[serde(default)]
    pub(crate) description: Option<String>,
    #[serde(default)]
    pub(crate) http_url_to_repo: String,
    #[serde(default)]
    pub(crate) ssh_url_to_repo: Option<String>,
    #[serde(default)]
    pub(crate) web_url: String,
    #[serde(default)]
    pub(crate) last_activity_at: String,
}

impl GlProject {
    pub(crate) fn into_summary(self, host: &str) -> ForgeRepositorySummary {
        let (namespace, name) = self
            .path_with_namespace
            .rsplit_once('/')
            .map(|(ns, n)| (ns.to_owned(), n.to_owned()))
            .unwrap_or_else(|| (String::new(), self.path_with_namespace.clone()));
        ForgeRepositorySummary {
            repo: ForgeRepoRef {
                provider_id: GitLabForgeProvider::ID.to_owned(),
                host: host.to_owned(),
                namespace,
                name,
            },
            default_branch: self.default_branch.unwrap_or_else(|| "main".into()),
            private: self.visibility.as_deref() != Some("public"),
            description: self.description,
            clone_url: self.http_url_to_repo,
            ssh_url: self.ssh_url_to_repo,
            web_url: self.web_url,
            updated_at: self.last_activity_at,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GlCommitId {
    pub(crate) id: String,
}

#[derive(Deserialize)]
pub(crate) struct GlBranch {
    pub(crate) name: String,
    pub(crate) commit: GlCommitId,
    #[serde(default)]
    pub(crate) protected: bool,
}

#[derive(Deserialize)]
pub(crate) struct GlTag {
    pub(crate) name: String,
    pub(crate) commit: GlCommitId,
}

#[derive(Deserialize)]
pub(crate) struct GlCommitItem {
    pub(crate) id: String,
    pub(crate) message: String,
    pub(crate) author_name: String,
    pub(crate) author_email: String,
    pub(crate) authored_date: String,
    #[serde(default)]
    pub(crate) parent_ids: Vec<String>,
}

#[derive(Deserialize)]
pub(crate) struct GlTreeItem {
    pub(crate) id: String,
    pub(crate) path: String,
    #[serde(rename = "type")]
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) mode: String,
}

#[derive(Deserialize)]
pub(crate) struct GlDiffItem {
    pub(crate) old_path: String,
    pub(crate) new_path: String,
    #[serde(default)]
    pub(crate) new_file: bool,
    #[serde(default)]
    pub(crate) renamed_file: bool,
    #[serde(default)]
    pub(crate) deleted_file: bool,
    #[serde(default)]
    pub(crate) diff: String,
}

#[derive(Deserialize)]
pub(crate) struct GlCompareResponse {
    #[serde(default)]
    pub(crate) diffs: Vec<GlDiffItem>,
}

#[derive(Deserialize)]
pub(crate) struct GlCommitCreated {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) web_url: Option<String>,
}
