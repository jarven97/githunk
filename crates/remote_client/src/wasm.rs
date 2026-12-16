use githunk_backend::BackendError;
use githunk_remote_proto::{RequestEnvelope, ResponseEnvelope, decode_frame, encode_frame};

/// Frame encoding/decoding helper for browser WebSocket binary messages in `apps/web`.
pub struct WebSocketCodec;

impl WebSocketCodec {
    pub fn encode_request(request: &RequestEnvelope) -> Result<Vec<u8>, BackendError> {
        encode_frame(request, false)
            .map_err(|e| BackendError::Transport(format!("ws encode failed: {e}")))
    }

    pub fn decode_response(bytes: &[u8]) -> Result<ResponseEnvelope, BackendError> {
        decode_frame(bytes).map_err(|e| BackendError::Transport(format!("ws decode failed: {e}")))
    }
}
