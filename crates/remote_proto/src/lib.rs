#[cfg(feature = "git-types")]
pub mod convert;
pub mod framing;
pub mod messages;
pub mod path_safety;

pub use framing::{
    DEFAULT_COMPRESS_THRESHOLD, FLAG_ZSTD, FRAME_HEADER_LEN, FrameError, MAX_FRAME_SIZE,
    MAX_IN_FLIGHT, decode_frame, encode_frame, read_frame_from, write_frame_to,
};
pub use messages::{
    PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope, RpcError, RpcErrorCode, RpcRequest,
    RpcResponse, ServerCapabilities, ServerEvent, WireActivityBranchScope,
    WireActivityCommitDetail, WireActivityCommitRecord, WireActivityHeaderScan,
    WireActivityRepoEntry, WireActivityRepoStatus, WireChangeKind, WireCommitLineStats,
    WireFileChange, WireHeaderScanOutcome, WireRawActivityAuthor, WireRepoContext,
};
pub use path_safety::{PathSafetyError, validate_repo_relative_path, validate_root_path};

#[cfg(not(target_family = "wasm"))]
pub use path_safety::canonicalize_within_root;
