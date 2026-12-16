use std::io::{Read, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

/// Maximum wire frame payload size (64 MiB).
pub const MAX_FRAME_SIZE: usize = 64 * 1024 * 1024;

/// Maximum concurrent in-flight RPC requests per connection.
pub const MAX_IN_FLIGHT: usize = 128;

/// Binary frame header size: 4-byte little-endian length + 1-byte flags.
pub const FRAME_HEADER_LEN: usize = 5;

/// Flag bit indicating the payload is zstd-compressed postcard bytes.
pub const FLAG_ZSTD: u8 = 0x01;

/// Minimum serialized size before compression is attempted.
pub const DEFAULT_COMPRESS_THRESHOLD: usize = 1024;

#[derive(Debug, Error)]
pub enum FrameError {
    #[error("frame payload too large: {size} bytes (max {MAX_FRAME_SIZE})")]
    TooLarge { size: usize },
    #[error("unsupported frame flags: {flags:#04x}")]
    UnsupportedFlags { flags: u8 },
    #[error("serialization error: {0}")]
    Encode(String),
    #[error("deserialization error: {0}")]
    Decode(String),
    #[error("compression error: {0}")]
    Compression(String),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("truncated frame header: expected {FRAME_HEADER_LEN} bytes, got {got}")]
    TruncatedHeader { got: usize },
    #[error("truncated frame payload: expected {expected} bytes, got {got}")]
    TruncatedPayload { expected: usize, got: usize },
}

/// Encodes a serializable message into a framed binary buffer:
/// `[u32 LE payload_len][u8 flags][payload...]`.
pub fn encode_frame<T: Serialize>(value: &T, compress: bool) -> Result<Vec<u8>, FrameError> {
    let raw = postcard::to_allocvec(value).map_err(|e| FrameError::Encode(e.to_string()))?;
    if raw.len() > MAX_FRAME_SIZE {
        return Err(FrameError::TooLarge { size: raw.len() });
    }

    #[cfg(all(feature = "compression", not(target_family = "wasm")))]
    let (flags, payload) = if compress && raw.len() >= DEFAULT_COMPRESS_THRESHOLD {
        let compressed =
            zstd::bulk::compress(&raw, 3).map_err(|e| FrameError::Compression(e.to_string()))?;
        if compressed.len() < raw.len() {
            (FLAG_ZSTD, compressed)
        } else {
            (0u8, raw)
        }
    } else {
        (0u8, raw)
    };

    #[cfg(not(all(feature = "compression", not(target_family = "wasm"))))]
    let (flags, payload) = {
        let _ = compress;
        (0u8, raw)
    };

    if payload.len() > MAX_FRAME_SIZE {
        return Err(FrameError::TooLarge {
            size: payload.len(),
        });
    }

    let mut out = Vec::with_capacity(FRAME_HEADER_LEN + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.push(flags);
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Decodes a single framed message from a complete byte slice.
pub fn decode_frame<T: DeserializeOwned>(frame: &[u8]) -> Result<T, FrameError> {
    if frame.len() < FRAME_HEADER_LEN {
        return Err(FrameError::TruncatedHeader { got: frame.len() });
    }
    let len = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
    let flags = frame[4];
    if len > MAX_FRAME_SIZE {
        return Err(FrameError::TooLarge { size: len });
    }
    let payload = &frame[FRAME_HEADER_LEN..];
    if payload.len() != len {
        return Err(FrameError::TruncatedPayload {
            expected: len,
            got: payload.len(),
        });
    }
    decode_payload(flags, payload)
}

fn decode_payload<T: DeserializeOwned>(flags: u8, payload: &[u8]) -> Result<T, FrameError> {
    match flags {
        0 => postcard::from_bytes(payload).map_err(|e| FrameError::Decode(e.to_string())),
        #[cfg(all(feature = "compression", not(target_family = "wasm")))]
        FLAG_ZSTD => {
            let decoded = zstd::bulk::decompress(payload, MAX_FRAME_SIZE)
                .map_err(|e| FrameError::Compression(e.to_string()))?;
            postcard::from_bytes(&decoded).map_err(|e| FrameError::Decode(e.to_string()))
        }
        other => Err(FrameError::UnsupportedFlags { flags: other }),
    }
}

/// Writes a framed message to any synchronous writer (e.g. UDS or stdio).
pub fn write_frame_to<W: Write, T: Serialize>(
    writer: &mut W,
    value: &T,
    compress: bool,
) -> Result<(), FrameError> {
    let frame = encode_frame(value, compress)?;
    writer
        .write_all(&frame)
        .map_err(|e| FrameError::Io(e.to_string()))?;
    writer.flush().map_err(|e| FrameError::Io(e.to_string()))
}

/// Reads a single framed message from any synchronous reader.
/// Returns `Ok(None)` on clean EOF before the header begins.
pub fn read_frame_from<R: Read, T: DeserializeOwned>(
    reader: &mut R,
) -> Result<Option<T>, FrameError> {
    let mut header = [0u8; FRAME_HEADER_LEN];
    let mut read = 0;
    while read < FRAME_HEADER_LEN {
        match reader.read(&mut header[read..]) {
            Ok(0) if read == 0 => return Ok(None),
            Ok(0) => return Err(FrameError::TruncatedHeader { got: read }),
            Ok(n) => read += n,
            Err(e) => return Err(FrameError::Io(e.to_string())),
        }
    }
    let len = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
    let flags = header[4];
    if len > MAX_FRAME_SIZE {
        return Err(FrameError::TooLarge { size: len });
    }
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .map_err(|e| FrameError::Io(e.to_string()))?;
    decode_payload(flags, &payload).map(Some)
}
