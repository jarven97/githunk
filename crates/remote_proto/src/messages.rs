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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireRefKind {
    LocalBranch,
    RemoteBranch,
    Tag,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireRefInfo {
    pub name: String,
    pub full_name: String,
    pub kind: WireRefKind,
    pub target_oid: String,
    pub is_head: bool,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireStashEntry {
    pub index: usize,
    pub oid: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireWorktreeInfo {
    pub path: String,
    pub branch: Option<String>,
    pub head_oid: Option<String>,
    pub is_main: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSubmoduleInfo {
    pub name: String,
    pub path: String,
    pub head_oid: Option<String>,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireCommitSummary {
    pub oid: String,
    pub parents: Vec<String>,
    pub author_name: String,
    pub author_email: String,
    pub timestamp: i64,
    pub subject: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireFileDiffData {
    pub path: String,
    pub old_content: Option<String>,
    pub new_content: Option<String>,
    pub is_binary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireRepoSummary {
    pub path: String,
    pub name: String,
    pub head_branch: Option<String>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WirePullMode {
    FetchAll,
    FastForwardIfPossible,
    FastForwardOnly,
    Rebase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireResetMode {
    Soft,
    Mixed,
    Hard,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireConflictStages {
    pub base: Option<String>,
    pub current: Option<String>,
    pub incoming: Option<String>,
    pub working: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireTerminalOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub cwd: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireBatchFileDiffTarget {
    Worktree {
        relative_path: String,
        staged: bool,
    },
    Commit {
        oid: String,
        relative_path: String,
    },
    CommitPair {
        base_oid: String,
        target_oid: String,
        relative_path: String,
    },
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
    DiscoverRepos,
    OpenRepo {
        path: String,
    },
    ListChanges {
        repo_path: String,
    },
    HeadHex {
        repo_path: String,
    },
    ListRefs {
        repo_path: String,
    },
    ListStashes {
        repo_path: String,
    },
    ListWorktrees {
        repo_path: String,
    },
    ListSubmodules {
        repo_path: String,
    },
    ListCommits {
        repo_path: String,
        limit: u32,
    },
    FileDiff {
        repo_path: String,
        relative_path: String,
        staged: bool,
    },
    CommitChanges {
        repo_path: String,
        oid: String,
    },
    CommitFileDiff {
        repo_path: String,
        oid: String,
        relative_path: String,
    },
    StageFile {
        repo_path: String,
        relative_path: String,
    },
    UnstageFile {
        repo_path: String,
        relative_path: String,
    },
    DiscardFile {
        repo_path: String,
        relative_path: String,
    },
    CheckoutRef {
        repo_path: String,
        ref_name: String,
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
    LoadSettings,
    SaveSettings {
        json: String,
    },
    LoadKeymap,
    SaveKeymap {
        json: String,
    },
    LoadWorkspaces,
    SaveWorkspaces {
        json: String,
    },
    Fetch {
        repo_path: String,
    },
    Pull {
        repo_path: String,
    },
    Push {
        repo_path: String,
    },
    StashPush {
        repo_path: String,
        message: Option<String>,
    },
    StashPop {
        repo_path: String,
        reference: Option<String>,
    },
    RevealInFileManager {
        repo_path: String,
        rel_path: Option<String>,
    },
    OpenInEditor {
        repo_path: String,
        rel_path: Option<String>,
        editor: Option<String>,
    },
    CreateBranch {
        repo_path: String,
        name: String,
        start_point: Option<String>,
        checkout: bool,
    },
    CreateTag {
        repo_path: String,
        name: String,
        target: Option<String>,
        message: Option<String>,
    },
    StageAll {
        repo_path: String,
    },
    UnstageAll {
        repo_path: String,
    },
    DiscardAll {
        repo_path: String,
    },
    StagePatch {
        repo_path: String,
        patch: Vec<u8>,
    },
    UnstagePatch {
        repo_path: String,
        patch: Vec<u8>,
    },
    DiscardPatch {
        repo_path: String,
        patch: Vec<u8>,
    },
    CommitWithOptions {
        repo_path: String,
        message: String,
        no_verify: bool,
        amend: bool,
    },
    DeleteBranch {
        repo_path: String,
        name: String,
    },
    RenameBranch {
        repo_path: String,
        from: String,
        to: String,
    },
    DeleteTag {
        repo_path: String,
        name: String,
    },
    StashApply {
        repo_path: String,
        reference: String,
    },
    StashDrop {
        repo_path: String,
        reference: String,
    },
    MergeBranch {
        repo_path: String,
        branch: String,
    },
    RebaseOnto {
        repo_path: String,
        target: String,
    },
    CherryPick {
        repo_path: String,
        oid: String,
    },
    RevertCommit {
        repo_path: String,
        oid: String,
    },
    ResetCommit {
        repo_path: String,
        oid: String,
        mode: WireResetMode,
    },
    PullWithMode {
        repo_path: String,
        mode: WirePullMode,
    },
    PushForce {
        repo_path: String,
    },
    ConflictStages {
        repo_path: String,
        relative_path: String,
    },
    WriteResolvedFile {
        repo_path: String,
        relative_path: String,
        content: String,
    },
    CommitPairChanges {
        repo_path: String,
        base_oid: String,
        target_oid: String,
    },
    CommitPairFileDiff {
        repo_path: String,
        base_oid: String,
        target_oid: String,
        relative_path: String,
    },
    RunTerminalCommand {
        cwd: String,
        command: String,
    },
    BatchFileDiffs {
        repo_path: String,
        targets: Vec<WireBatchFileDiffTarget>,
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
    DiscoveredRepos(Vec<WireRepoSummary>),
    RepoOpened(WireRepoContext),
    Changes(Vec<WireFileChange>),
    HeadHex(Option<String>),
    Refs(Vec<WireRefInfo>),
    Stashes(Vec<WireStashEntry>),
    Worktrees(Vec<WireWorktreeInfo>),
    Submodules(Vec<WireSubmoduleInfo>),
    Commits(Vec<WireCommitSummary>),
    FileDiff(WireFileDiffData),
    BatchFileDiffs(Vec<WireFileDiffData>),
    Unit,
    ActivityRepos(Vec<WireActivityRepoEntry>),
    UserEmails(Vec<String>),
    HeaderScan(WireHeaderScanOutcome),
    LineStats(Vec<([u8; 20], WireCommitLineStats)>),
    CommitsSummary(Vec<WireActivityCommitDetail>),
    JsonDocument(Option<String>),
    ConflictStages(WireConflictStages),
    TerminalOutput(WireTerminalOutput),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerEvent {
    RepoChanged { repo_path: String },
    Notice { message: String },
}
