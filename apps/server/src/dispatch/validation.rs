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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_json_object_accepts_only_objects() {
        assert!(validate_json_object(r#"{"a":1}"#, "settings").is_ok());
        assert!(validate_json_object("{}", "settings").is_ok());

        for bad in ["[]", "123", "\"str\"", "null", "{bad"] {
            let err = validate_json_object(bad, "settings").expect_err("must reject non-object");
            assert_eq!(err.code, RpcErrorCode::InvalidRequest);
        }
    }

    #[test]
    fn validate_ref_arg_rejects_flag_control_and_empty_inputs() {
        for ok in ["main", "refs/heads/feat/x", "HEAD~1", "v1.0.0"] {
            assert!(validate_ref_arg(ok, "ref").is_ok());
        }
        for bad in ["", "   ", "--exec=sh", "-n", "a\0b", "a\nb", "a\rb"] {
            let err = validate_ref_arg(bad, "ref").expect_err("must reject unsafe ref");
            assert_eq!(err.code, RpcErrorCode::InvalidRequest);
        }
    }

    #[test]
    fn parse_oid_hex_validates_length_and_hex_digits() {
        let lower = "0123456789abcdef0123456789abcdef01234567";
        let upper = "0123456789ABCDEF0123456789ABCDEF01234567";
        let oid = parse_oid_hex(lower, "oid").expect("valid lowercase oid");
        assert_eq!(
            parse_oid_hex(upper, "oid").expect("valid uppercase oid"),
            oid
        );
        assert_eq!(oid[0], 0x01);
        assert_eq!(oid[19], 0x67);

        for bad in [
            "",
            "0123456",
            "0123456789abcdef0123456789abcdef012345678",
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
        ] {
            let err = parse_oid_hex(bad, "oid").expect_err("must reject invalid oid");
            assert_eq!(err.code, RpcErrorCode::InvalidRequest);
        }
    }

    #[test]
    fn constant_time_eq_handles_equal_and_unequal_tokens() {
        assert!(constant_time_eq("", ""));
        assert!(constant_time_eq("secret-token-123", "secret-token-123"));
        assert!(!constant_time_eq("secret-token-123", "secret-token-124"));
        assert!(!constant_time_eq("short", "longer-token"));
    }

    #[test]
    fn map_backend_error_maps_all_variants_to_expected_rpc_codes() {
        assert_eq!(
            map_backend_error(BackendError::InvalidInput("x".into())).code,
            RpcErrorCode::InvalidRequest
        );
        assert_eq!(
            map_backend_error(BackendError::Unsupported("x".into())).code,
            RpcErrorCode::InvalidRequest
        );
        assert_eq!(
            map_backend_error(BackendError::Git("x".into())).code,
            RpcErrorCode::GitError
        );
        assert_eq!(
            map_backend_error(BackendError::NotFound("x".into())).code,
            RpcErrorCode::NotFound
        );
        assert_eq!(
            map_backend_error(BackendError::Io("x".into())).code,
            RpcErrorCode::Internal
        );
        assert_eq!(
            map_backend_error(BackendError::Transport("x".into())).code,
            RpcErrorCode::Internal
        );
        assert_eq!(
            map_backend_error(BackendError::Cancelled).code,
            RpcErrorCode::Internal
        );
    }
}
