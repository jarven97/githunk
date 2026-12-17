#[cfg(feature = "git-types")]
pub mod convert;
pub mod framing;
pub mod messages;
pub mod path_safety;

pub use framing::{
    CompressionMode, DEFAULT_COMPRESS_THRESHOLD, FLAG_DEFLATE, FLAG_ZSTD, FRAME_HEADER_LEN,
    FrameDecoder, FrameError, MAX_FRAME_SIZE, MAX_IN_FLIGHT, decode_frame, decode_frame_with_limit,
    encode_frame, encode_frame_with, read_frame_from, write_frame_to,
};
pub use messages::{
    PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope, RpcError, RpcErrorCode, RpcRequest,
    RpcResponse, ServerCapabilities, ServerEvent, WireActivityBranchScope,
    WireActivityCommitDetail, WireActivityCommitRecord, WireActivityHeaderScan,
    WireActivityRepoEntry, WireActivityRepoStatus, WireBatchFileDiffTarget, WireChangeKind,
    WireCommitLineStats, WireConflictStages, WireFileChange, WireHeaderScanOutcome, WirePullMode,
    WireRawActivityAuthor, WireRepoContext, WireResetMode, WireTerminalOutput,
};
pub use path_safety::{PathSafetyError, validate_repo_relative_path, validate_root_path};

#[cfg(not(target_family = "wasm"))]
pub use path_safety::canonicalize_within_root;
