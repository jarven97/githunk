use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerCapabilities {
    pub protocol_version: u32,
    pub server_version: String,
    pub read_only: bool,
    pub compression_zstd: bool,
    pub max_frame_size: u32,
    pub max_in_flight: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RpcErrorCode {
    ProtocolMismatch,
    InvalidRequest,
    InvalidPath,
    ReadOnly,
    Unauthorized,
    NotFound,
    GitError,
    Internal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: RpcErrorCode,
    pub message: String,
}

impl RpcError {
    pub fn new(code: RpcErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireRepoContext {
    pub work_dir: String,
    pub git_dir: String,
    pub common_dir: String,
    pub parent_stack: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireChangeKind {
    Added,
    Deleted,
    Modified,
    TypeChanged,
    Conflict,
    Untracked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireFileChange {
    pub path: String,
    pub old_path: Option<String>,
    pub staged: Option<WireChangeKind>,
    pub unstaged: Option<WireChangeKind>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireActivityBranchScope {
    LocalBranchesAndHead,
    HeadOnly,
    AllRefs,
    SingleRef(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireActivityRepoStatus {
    Ready {
        context: WireRepoContext,
        display_name: String,
        local_branches: Vec<String>,
    },
    Missing,
    Invalid(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireActivityRepoEntry {
    pub input_path: String,
    pub status: WireActivityRepoStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireRawActivityAuthor {
    pub name: String,
    pub email: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireActivityCommitRecord {
    pub oid: [u8; 20],
    pub author_ix: u32,
    pub authored_ts: i64,
    pub committed_ts: i64,
    pub is_merge: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireCommitLineStats {
    pub insertions: u32,
    pub deletions: u32,
    pub files_changed: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireActivityHeaderScan {
    pub common_dir: String,
    pub refs_fingerprint: u64,
    pub tip_oids: Vec<[u8; 20]>,
    pub authors: Vec<WireRawActivityAuthor>,
    pub commits: Vec<WireActivityCommitRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireHeaderScanOutcome {
    Unchanged,
    Updated(WireActivityHeaderScan),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireActivityCommitDetail {
    pub oid: [u8; 20],
    pub author_name: String,
    pub author_email: String,
    pub authored_ts: i64,
    pub subject: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestEnvelope {
    pub id: u64,
    pub request: RpcRequest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RpcRequest {
    Handshake {
        protocol_version: u32,
        client_name: String,
        auth_token: Option<String>,
    },
    Ping,
    OpenRepo {
        path: String,
    },
    ListChanges {
        repo_path: String,
    },
    HeadHex {
        repo_path: String,
    },
    StageFile {
        repo_path: String,
        relative_path: String,
    },
    UnstageFile {
        repo_path: String,
        relative_path: String,
    },
    Commit {
        repo_path: String,
        message: String,
    },
    ActivityResolveRepos {
        roots: Vec<String>,
    },
    ActivityReadUserEmails {
        repo_roots: Vec<String>,
    },
    ActivityScanHeadersIncremental {
        context: WireRepoContext,
        scope: WireActivityBranchScope,
        use_mailmap: bool,
        cached_fingerprint: Option<u64>,
    },
    ActivityScanLineStatsForOids {
        context: WireRepoContext,
        oids: Vec<[u8; 20]>,
    },
    ActivityScanLineStatsSince {
        context: WireRepoContext,
        scope: WireActivityBranchScope,
        since_ts: Option<i64>,
    },
    ActivityLoadCommitsSummary {
        context: WireRepoContext,
        oids: Vec<[u8; 20]>,
        use_mailmap: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponseEnvelope {
    pub id: u64,
    pub result: Result<RpcResponse, RpcError>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RpcResponse {
    Handshake(ServerCapabilities),
    Pong,
    RepoOpened(WireRepoContext),
    Changes(Vec<WireFileChange>),
    HeadHex(Option<String>),
    Unit,
    ActivityRepos(Vec<WireActivityRepoEntry>),
    UserEmails(Vec<String>),
    HeaderScan(WireHeaderScanOutcome),
    LineStats(Vec<([u8; 20], WireCommitLineStats)>),
    CommitsSummary(Vec<WireActivityCommitDetail>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerEvent {
    RepoChanged { repo_path: String },
    Notice { message: String },
}
