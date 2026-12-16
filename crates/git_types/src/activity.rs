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
