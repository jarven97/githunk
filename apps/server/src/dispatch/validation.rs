use githunk_backend::BackendError;
use githunk_plugin_remote_proto::{RpcError, RpcErrorCode};
use sha2::{Digest, Sha256};

pub(super) fn map_backend_error(error: BackendError) -> RpcError {
    match error {
        BackendError::InvalidInput(msg) => RpcError::new(RpcErrorCode::InvalidRequest, msg),
        BackendError::Unsupported(msg) => RpcError::new(RpcErrorCode::InvalidRequest, msg),
        BackendError::Git(msg) => RpcError::new(RpcErrorCode::GitError, msg),
        BackendError::Io(msg) => RpcError::new(RpcErrorCode::Internal, msg),
        BackendError::Transport(msg) => RpcError::new(RpcErrorCode::Internal, msg),
        BackendError::NotFound(msg) => RpcError::new(RpcErrorCode::NotFound, msg),
        BackendError::Cancelled => RpcError::new(RpcErrorCode::Internal, "operation cancelled"),
    }
}

pub(super) fn map_path_error(error: githunk_plugin_remote_proto::PathSafetyError) -> RpcError {
    RpcError::new(RpcErrorCode::InvalidPath, error.to_string())
}

pub(super) fn validate_json_object(raw: &str, label: &str) -> Result<(), RpcError> {
    let parsed: serde_json::Value = serde_json::from_str(raw).map_err(|e| {
        RpcError::new(
            RpcErrorCode::InvalidRequest,
            format!("invalid {label} json: {e}"),
        )
    })?;
    if !parsed.is_object() {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            format!("{label} document must be a JSON object"),
        ));
    }
    Ok(())
}

pub(super) fn validate_ref_arg(value: &str, label: &str) -> Result<(), RpcError> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.contains(char::from(0))
        || trimmed.contains('\n')
        || trimmed.contains('\r')
    {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            format!("invalid {label}"),
        ));
    }
    Ok(())
}

pub(super) fn parse_oid_hex(raw: &str, label: &str) -> Result<[u8; 20], RpcError> {
    let hex = raw.trim();
    if hex.len() != 40 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            format!("invalid {label}: expected 40-char hex OID"),
        ));
    }
    let mut out = [0u8; 20];
    for (idx, chunk) in hex.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let pair = std::str::from_utf8(chunk)
            .map_err(|_| RpcError::new(RpcErrorCode::InvalidRequest, format!("invalid {label}")))?;
        out[idx] = u8::from_str_radix(pair, 16)
            .map_err(|_| RpcError::new(RpcErrorCode::InvalidRequest, format!("invalid {label}")))?;
    }
    Ok(out)
}

pub(super) fn constant_time_eq(a: &str, b: &str) -> bool {
    let ha = Sha256::digest(a.as_bytes());
    let hb = Sha256::digest(b.as_bytes());
    let mut diff = 0u8;
    for (x, y) in ha.iter().zip(hb.iter()) {
        diff |= x ^ y;
    }
    diff == 0 && a.len() == b.len()
}
