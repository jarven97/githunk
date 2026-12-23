use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::context::RepoContext;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActivityBranchScope {
    #[default]
    LocalBranchesAndHead,
    HeadOnly,
    AllRefs,
    SingleRef(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ActivityRepoStatus {
    Ready {
        context: RepoContext,
        display_name: String,
        local_branches: Vec<String>,
    },
    Missing,
    Invalid(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityRepoEntry {
    pub input_path: PathBuf,
    pub status: ActivityRepoStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawActivityAuthor {
    pub name: Arc<str>,
    pub email: Arc<str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityCommitRecord {
    pub oid: [u8; 20],
    pub author_ix: u32,
    pub authored_ts: i64,
    pub committed_ts: i64,
    pub is_merge: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitLineStats {
    pub insertions: u32,
    pub deletions: u32,
    pub files_changed: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RepoActivityHeaderScan {
    pub common_dir: PathBuf,
    pub refs_fingerprint: u64,
    pub tip_oids: Vec<[u8; 20]>,
    pub authors: Vec<RawActivityAuthor>,
    pub commits: Vec<ActivityCommitRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum IncrementalHeaderScanOutcome {
    Unchanged,
    Updated(RepoActivityHeaderScan),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityCommitDetail {
    pub oid: [u8; 20],
    pub author_name: String,
    pub author_email: String,
    pub authored_ts: i64,
    pub subject: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RangeAuthorInfo {
    pub name: String,
    pub email: String,
    pub commit_count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RangeAuthorSummary {
    pub commit_count: u32,
    pub insertions: u64,
    pub deletions: u64,
    pub authors: Vec<RangeAuthorInfo>,
    pub file_authors: HashMap<PathBuf, Vec<(String, String)>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityWeekStart {
    #[default]
    Sunday,
    Monday,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityDateBasis {
    #[default]
    AuthorDate,
    CommitterDate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorAliasGroupConfig {
    pub id: String,
    pub display_name: String,
    pub emails: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AliasEmailConflict {
    pub group_id: String,
    pub email: String,
    pub winning_group_id: String,
    pub winning_group_name: String,
}

pub fn parse_alias_emails(raw: &str) -> Vec<String> {
    let mut unique = Vec::new();
    for token in raw.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace()) {
        let normalized = token.trim().to_lowercase();
        if !normalized.is_empty() && !unique.contains(&normalized) {
            unique.push(normalized);
        }
    }
    unique
}

pub fn validate_alias_groups(groups: &[AuthorAliasGroupConfig]) -> Vec<AliasEmailConflict> {
    let mut claimed: HashMap<String, (String, String)> = HashMap::new();
    let mut conflicts = Vec::new();
    for group in groups {
        for raw_email in &group.emails {
            let email = raw_email.trim().to_lowercase();
            if email.is_empty() {
                continue;
            }
            if let Some((win_id, win_name)) = claimed.get(&email) {
                conflicts.push(AliasEmailConflict {
                    group_id: group.id.clone(),
                    email,
                    winning_group_id: win_id.clone(),
                    winning_group_name: win_name.clone(),
                });
            } else {
                claimed.insert(email, (group.id.clone(), group.display_name.clone()));
            }
        }
    }
    conflicts
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActivityPreferences {
    pub branch_scope: ActivityBranchScope,
    pub include_merges: bool,
    pub week_start: ActivityWeekStart,
    pub date_basis: ActivityDateBasis,
    pub use_mailmap: bool,
    pub large_commit_threshold: u64,
    pub author_alias_groups: Vec<AuthorAliasGroupConfig>,
    pub report_column_widths: Option<[f32; 9]>,
    pub sidebar_width: Option<f32>,
    pub sidebar_collapsed: bool,
}

impl Default for ActivityPreferences {
    fn default() -> Self {
        Self {
            branch_scope: ActivityBranchScope::LocalBranchesAndHead,
            include_merges: false,
            week_start: ActivityWeekStart::Sunday,
            date_basis: ActivityDateBasis::AuthorDate,
            use_mailmap: true,
            large_commit_threshold: 500,
            author_alias_groups: Vec::new(),
            report_column_widths: None,
            sidebar_width: None,
            sidebar_collapsed: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskCacheSummary {
    pub files: usize,
    pub commits: usize,
    pub total_bytes: u64,
}
