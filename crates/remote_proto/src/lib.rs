pub mod convert;
pub mod framing;
pub mod messages;
pub mod path_safety;
pub mod plugin_rpc;

pub use framing::{
    CompressionMode, DEFAULT_COMPRESS_THRESHOLD, FLAG_DEFLATE, FLAG_ZSTD, FRAME_HEADER_LEN,
    FrameDecoder, FrameError, MAX_FRAME_SIZE, MAX_IN_FLIGHT, decode_frame, decode_frame_with_limit,
    decode_frame_with_limit_measured, decode_payload_with_limit, encode_frame, encode_frame_with,
    read_frame_from, read_frame_from_with_limit, write_frame_to,
};
pub use messages::{
    PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope, RpcError, RpcErrorCode, RpcRequest,
    RpcResponse, ServerCapabilities, WireActivityBranchScope, WireActivityCommitDetail,
    WireActivityCommitRecord, WireActivityHeaderScan, WireActivityRepoEntry,
    WireActivityRepoStatus, WireBatchFileDiffTarget, WireChangeKind, WireCommitHistory,
    WireCommitInfo, WireCommitLineStats, WireConflictStages, WireFileChange, WireHeaderScanOutcome,
    WireHistoryVisibility, WirePtyPollOutput, WirePtySessionInfo, WirePullMode,
    WireRawActivityAuthor, WireRepoContext, WireResetMode, WireTerminalOutput,
    WireVisibilityTarget,
};
pub use path_safety::{PathSafetyError, validate_repo_relative_path, validate_root_path};
pub use plugin_rpc::{PluginRpcContext, PluginRpcHandler};

#[cfg(not(target_family = "wasm"))]
pub use path_safety::canonicalize_within_root;

/// Serializes any `serde::Serialize` domain payload using `postcard` for compact
/// lossless transport inside `RpcRequest` / `RpcResponse` byte buffers.
pub fn encode_payload<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, String> {
    postcard::to_allocvec(value).map_err(|e| e.to_string())
}

/// Deserializes a domain payload previously encoded with [`encode_payload`].
pub fn decode_payload<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    postcard::from_bytes(bytes).map_err(|e| e.to_string())
}
