use githunk_plugin_forge_api::{
    CiState, ForgeComment, ForgeItemState, ForgeLabel, ForgeRepoRef, ForgeRepositorySummary,
    ForgeUser, IssueSummary, PullRequestSummary,
};
use serde::Deserialize;

use crate::GitHubForgeProvider;

#[derive(Deserialize)]
pub(crate) struct GhDeviceCodeResponse {
    pub(crate) device_code: String,
    pub(crate) user_code: String,
    pub(crate) verification_uri: String,
    pub(crate) expires_in: u64,
    #[serde(default)]
    pub(crate) interval: u64,
}

#[derive(Deserialize)]
pub(crate) struct GhDevicePollResponse {
    #[serde(default)]
    pub(crate) access_token: Option<String>,
    #[serde(default)]
    pub(crate) refresh_token: Option<String>,
    #[serde(default)]
    pub(crate) token_type: Option<String>,
    #[serde(default)]
    pub(crate) scope: Option<String>,
    #[serde(default)]
    pub(crate) expires_in: Option<u64>,
    #[serde(default)]
    pub(crate) error: Option<String>,
    #[serde(default)]
    pub(crate) interval: Option<u64>,
}

#[derive(Deserialize)]
pub(crate) struct GhAuthenticatedUser {
    pub(crate) login: String,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) email: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct GhUserEmail {
    pub(crate) email: String,
}

#[derive(Deserialize)]
pub(crate) struct GhOrg {
    pub(crate) login: String,
}

#[derive(Deserialize)]
pub(crate) struct GhUser {
    pub(crate) login: String,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) avatar_url: Option<String>,
}

impl From<GhUser> for ForgeUser {
    fn from(u: GhUser) -> Self {
        Self {
            login: u.login,
            display_name: u.name,
            avatar_url: u.avatar_url,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GhLabel {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) color: Option<String>,
}

impl From<GhLabel> for ForgeLabel {
    fn from(l: GhLabel) -> Self {
        Self {
            name: l.name,
            color: l.color,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GhBranchRef {
    #[serde(rename = "ref")]
    pub(crate) branch: String,
    #[serde(default)]
    pub(crate) sha: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct GhPullRequest {
    pub(crate) number: u64,
    #[serde(default)]
    pub(crate) node_id: Option<String>,
    pub(crate) title: String,
    pub(crate) state: String,
    #[serde(default)]
    pub(crate) draft: bool,
    #[serde(default)]
    pub(crate) merged_at: Option<String>,
    #[serde(default)]
    pub(crate) body: Option<String>,
    #[serde(default)]
    pub(crate) mergeable: Option<bool>,
    #[serde(default)]
    pub(crate) changed_files: Option<u32>,
    pub(crate) user: GhUser,
    pub(crate) head: GhBranchRef,
    pub(crate) base: GhBranchRef,
    pub(crate) html_url: String,
    #[serde(default)]
    pub(crate) labels: Vec<GhLabel>,
    #[serde(default)]
    pub(crate) comments: u32,
    #[serde(default)]
    pub(crate) created_at: String,
    #[serde(default)]
    pub(crate) updated_at: String,
}

impl GhPullRequest {
    pub(crate) fn into_summary(self) -> PullRequestSummary {
        let state = if self.merged_at.is_some() {
            ForgeItemState::Merged
        } else if self.state.eq_ignore_ascii_case("open") {
            ForgeItemState::Open
        } else {
            ForgeItemState::Closed
        };
        PullRequestSummary {
            number: self.number,
            title: self.title,
            state,
            is_draft: self.draft,
            author: self.user.into(),
            source_branch: self.head.branch,
            target_branch: self.base.branch,
            url: self.html_url,
            labels: self.labels.into_iter().map(Into::into).collect(),
            ci_state: CiState::Unknown,
            comments_count: self.comments,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GhIssue {
    pub(crate) number: u64,
    pub(crate) title: String,
    pub(crate) state: String,
    #[serde(default)]
    pub(crate) body: Option<String>,
    pub(crate) user: GhUser,
    #[serde(default)]
    pub(crate) labels: Vec<GhLabel>,
    #[serde(default)]
    pub(crate) assignees: Vec<GhUser>,
    pub(crate) html_url: String,
    #[serde(default)]
    pub(crate) comments: u32,
    #[serde(default)]
    pub(crate) created_at: String,
    #[serde(default)]
    pub(crate) updated_at: String,
    #[serde(default)]
    pub(crate) pull_request: Option<serde_json::Value>,
}

impl GhIssue {
    pub(crate) fn into_summary(self) -> IssueSummary {
        let state = if self.state.eq_ignore_ascii_case("open") {
            ForgeItemState::Open
        } else {
            ForgeItemState::Closed
        };
        IssueSummary {
            number: self.number,
            title: self.title,
            state,
            author: self.user.into(),
            labels: self.labels.into_iter().map(Into::into).collect(),
            assignees: self.assignees.into_iter().map(Into::into).collect(),
            url: self.html_url,
            comments_count: self.comments,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GhComment {
    pub(crate) id: u64,
    pub(crate) user: GhUser,
    pub(crate) body: String,
    #[serde(default)]
    pub(crate) path: Option<String>,
    #[serde(default)]
    pub(crate) line: Option<u32>,
    #[serde(default)]
    pub(crate) created_at: String,
}

impl GhComment {
    pub(crate) fn into_comment(self) -> ForgeComment {
        ForgeComment {
            id: self.id.to_string(),
            author: self.user.into(),
            body: self.body,
            path: self.path,
            line: self.line,
            created_at: self.created_at,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GhRepo {
    pub(crate) name: String,
    pub(crate) owner: GhUser,
    #[serde(default)]
    pub(crate) default_branch: String,
    #[serde(default)]
    pub(crate) private: bool,
    #[serde(default)]
    pub(crate) description: Option<String>,
    #[serde(default)]
    pub(crate) clone_url: String,
    #[serde(default)]
    pub(crate) ssh_url: Option<String>,
    #[serde(default)]
    pub(crate) html_url: String,
    #[serde(default)]
    pub(crate) updated_at: String,
}

impl GhRepo {
    pub(crate) fn into_summary(self, host: &str) -> ForgeRepositorySummary {
        ForgeRepositorySummary {
            repo: ForgeRepoRef {
                provider_id: GitHubForgeProvider::ID.to_owned(),
                host: host.to_owned(),
                namespace: self.owner.login,
                name: self.name,
            },
            default_branch: if self.default_branch.is_empty() {
                "main".into()
            } else {
                self.default_branch
            },
            private: self.private,
            description: self.description,
            clone_url: self.clone_url,
            ssh_url: self.ssh_url,
            web_url: self.html_url,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct GhCheckRun {
    pub(crate) status: String,
    #[serde(default)]
    pub(crate) conclusion: Option<String>,
    #[serde(default)]
    pub(crate) html_url: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct GhCheckRunsResponse {
    pub(crate) total_count: u32,
    #[serde(default)]
    pub(crate) check_runs: Vec<GhCheckRun>,
}

#[derive(Deserialize)]
pub(crate) struct GhShaRef {
    pub(crate) sha: String,
}

#[derive(Deserialize)]
pub(crate) struct GhBranch {
    pub(crate) name: String,
    pub(crate) commit: GhShaRef,
    #[serde(default)]
    pub(crate) protected: bool,
}

#[derive(Deserialize)]
pub(crate) struct GhTag {
    pub(crate) name: String,
    pub(crate) commit: GhShaRef,
}

#[derive(Deserialize)]
pub(crate) struct GhCommitAuthor {
    pub(crate) name: String,
    pub(crate) email: String,
    pub(crate) date: String,
}

#[derive(Deserialize)]
pub(crate) struct GhCommitDetail {
    pub(crate) message: String,
    pub(crate) author: GhCommitAuthor,
}

#[derive(Deserialize)]
pub(crate) struct GhCommitItem {
    pub(crate) sha: String,
    pub(crate) commit: GhCommitDetail,
    #[serde(default)]
    pub(crate) parents: Vec<GhShaRef>,
}

#[derive(Deserialize)]
pub(crate) struct GhTreeItem {
    pub(crate) path: String,
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) sha: String,
    #[serde(default)]
    pub(crate) size: Option<u64>,
    #[serde(default)]
    pub(crate) mode: String,
}

#[derive(Deserialize)]
pub(crate) struct GhTreeResponse {
    #[serde(default)]
    pub(crate) tree: Vec<GhTreeItem>,
}

#[derive(Deserialize)]
pub(crate) struct GhCompareFile {
    pub(crate) filename: String,
    #[serde(default)]
    pub(crate) previous_filename: Option<String>,
    pub(crate) status: String,
    #[serde(default)]
    pub(crate) additions: u32,
    #[serde(default)]
    pub(crate) deletions: u32,
    #[serde(default)]
    pub(crate) patch: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct GhCompareResponse {
    #[serde(default)]
    pub(crate) files: Vec<GhCompareFile>,
}

#[derive(Deserialize)]
pub(crate) struct GhShaResponse {
    pub(crate) sha: String,
}

#[derive(Deserialize)]
pub(crate) struct GhCommitCreated {
    pub(crate) sha: String,
    #[serde(default)]
    pub(crate) html_url: Option<String>,
}
