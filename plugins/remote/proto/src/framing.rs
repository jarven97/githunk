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

/// Flag bit indicating the payload is raw-deflate-compressed postcard bytes
/// (supported on both native and wasm32 WebSocket transports).
pub const FLAG_DEFLATE: u8 = 0x02;

/// Minimum serialized size before compression is attempted.
pub const DEFAULT_COMPRESS_THRESHOLD: usize = 1024;

/// Compression algorithm selection when encoding wire frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionMode {
    None,
    Zstd,
    Deflate,
}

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
    let mode = if compress {
        CompressionMode::Zstd
    } else {
        CompressionMode::None
    };
    encode_frame_with(value, mode)
}

/// Encodes a serializable message into a framed binary buffer using the
/// requested compression algorithm when payload size meets the threshold.
pub fn encode_frame_with<T: Serialize>(
    value: &T,
    mode: CompressionMode,
) -> Result<Vec<u8>, FrameError> {
    let raw = postcard::to_allocvec(value).map_err(|e| FrameError::Encode(e.to_string()))?;
    if raw.len() > MAX_FRAME_SIZE {
        return Err(FrameError::TooLarge { size: raw.len() });
    }

    let (flags, payload) = if raw.len() >= DEFAULT_COMPRESS_THRESHOLD {
        match mode {
            CompressionMode::None => (0u8, raw),
            CompressionMode::Zstd => {
                #[cfg(all(feature = "compression", not(target_family = "wasm")))]
                {
                    let compressed = zstd::bulk::compress(&raw, 3)
                        .map_err(|e| FrameError::Compression(e.to_string()))?;
                    if compressed.len() < raw.len() {
                        (FLAG_ZSTD, compressed)
                    } else {
                        (0u8, raw)
                    }
                }
                #[cfg(not(all(feature = "compression", not(target_family = "wasm"))))]
                {
                    (0u8, raw)
                }
            }
            CompressionMode::Deflate => {
                #[cfg(feature = "deflate")]
                {
                    let mut encoder = flate2::write::DeflateEncoder::new(
                        Vec::with_capacity(raw.len() / 2),
                        flate2::Compression::fast(),
                    );
                    encoder
                        .write_all(&raw)
                        .map_err(|e| FrameError::Compression(e.to_string()))?;
                    let compressed = encoder
                        .finish()
                        .map_err(|e| FrameError::Compression(e.to_string()))?;
                    if compressed.len() < raw.len() {
                        (FLAG_DEFLATE, compressed)
                    } else {
                        (0u8, raw)
                    }
                }
                #[cfg(not(feature = "deflate"))]
                {
                    (0u8, raw)
                }
            }
        }
    } else {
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

/// Decodes a single framed message from a complete byte slice using `MAX_FRAME_SIZE`.
pub fn decode_frame<T: DeserializeOwned>(frame: &[u8]) -> Result<T, FrameError> {
    decode_frame_with_limit(frame, MAX_FRAME_SIZE)
}

/// Decodes a single framed message from a complete byte slice while enforcing
/// an upper payload limit (clamped to `MAX_FRAME_SIZE`).
pub fn decode_frame_with_limit<T: DeserializeOwned>(
    frame: &[u8],
    max_frame_size: usize,
) -> Result<T, FrameError> {
    decode_frame_with_limit_measured(frame, max_frame_size).map(|(value, _)| value)
}

/// Decodes a single framed message and also returns the decompressed (or raw)
/// payload byte length for memory-budget accounting.
pub fn decode_frame_with_limit_measured<T: DeserializeOwned>(
    frame: &[u8],
    max_frame_size: usize,
) -> Result<(T, usize), FrameError> {
    if frame.len() < FRAME_HEADER_LEN {
        return Err(FrameError::TruncatedHeader { got: frame.len() });
    }
    let len = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
    let flags = frame[4];
    let effective_limit = max_frame_size.min(MAX_FRAME_SIZE);
    if len > effective_limit {
        return Err(FrameError::TooLarge { size: len });
    }
    let payload = &frame[FRAME_HEADER_LEN..];
    if payload.len() != len {
        return Err(FrameError::TruncatedPayload {
            expected: len,
            got: payload.len(),
        });
    }
    decode_payload_measured(flags, payload, effective_limit)
}

/// Public helper decoding a raw framed payload `(flags, payload)` under a strict
/// decoded-size cap (safe to invoke on a blocking worker pool).
pub fn decode_payload_with_limit<T: DeserializeOwned>(
    flags: u8,
    payload: &[u8],
    max_decoded_size: usize,
) -> Result<T, FrameError> {
    decode_payload_measured(flags, payload, max_decoded_size.min(MAX_FRAME_SIZE))
        .map(|(value, _)| value)
}

fn decode_payload_measured<T: DeserializeOwned>(
    flags: u8,
    payload: &[u8],
    max_decoded_size: usize,
) -> Result<(T, usize), FrameError> {
    match flags {
        0 => {
            let value =
                postcard::from_bytes(payload).map_err(|e| FrameError::Decode(e.to_string()))?;
            Ok((value, payload.len()))
        }
        #[cfg(all(feature = "compression", not(target_family = "wasm")))]
        FLAG_ZSTD => {
            let decoder = zstd::stream::read::Decoder::new(payload)
                .map_err(|e| FrameError::Compression(e.to_string()))?;
            let mut decoded = Vec::new();
            decoder
                .take((max_decoded_size as u64).saturating_add(1))
                .read_to_end(&mut decoded)
                .map_err(|e| FrameError::Compression(e.to_string()))?;
            if decoded.len() > max_decoded_size {
                return Err(FrameError::TooLarge {
                    size: decoded.len(),
                });
            }
            let value =
                postcard::from_bytes(&decoded).map_err(|e| FrameError::Decode(e.to_string()))?;
            Ok((value, decoded.len()))
        }
        #[cfg(feature = "deflate")]
        FLAG_DEFLATE => {
            let decoder = flate2::read::DeflateDecoder::new(payload);
            let mut decoded = Vec::new();
            decoder
                .take((max_decoded_size as u64).saturating_add(1))
                .read_to_end(&mut decoded)
                .map_err(|e| FrameError::Compression(e.to_string()))?;
            if decoded.len() > max_decoded_size {
                return Err(FrameError::TooLarge {
                    size: decoded.len(),
                });
            }
            let value =
                postcard::from_bytes(&decoded).map_err(|e| FrameError::Decode(e.to_string()))?;
            Ok((value, decoded.len()))
        }
        other => {
            let _ = max_decoded_size;
            Err(FrameError::UnsupportedFlags { flags: other })
        }
    }
}

fn decode_payload<T: DeserializeOwned>(
    flags: u8,
    payload: &[u8],
    max_decoded_size: usize,
) -> Result<T, FrameError> {
    decode_payload_measured(flags, payload, max_decoded_size).map(|(value, _)| value)
}

/// Reusable incremental frame decoder that buffers streaming reads and parses
/// incoming frames without reallocating the staging buffer per message.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
    read_pos: usize,
}

impl FrameDecoder {
    const COMPACT_THRESHOLD: usize = 64 * 1024;
    const SHRINK_THRESHOLD: usize = 1024 * 1024;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity),
            read_pos: 0,
        }
    }

    /// Appends newly read stream bytes into the internal buffer.
    pub fn push(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.buf.extend_from_slice(bytes);
    }

    /// Returns the number of unconsumed bytes currently buffered.
    pub fn buffered_len(&self) -> usize {
        self.buf.len().saturating_sub(self.read_pos)
    }

    /// Returns `true` if there are partial/unconsumed bytes in the buffer.
    pub fn has_pending_bytes(&self) -> bool {
        self.buffered_len() > 0
    }

    /// Extracts the next raw frame `(flags, payload_bytes)` without running
    /// decompression on the caller's thread so async servers can offload
    /// decompression to a blocking worker pool.
    pub fn try_take_next_raw(
        &mut self,
        max_frame_size: usize,
    ) -> Result<Option<(u8, Vec<u8>)>, FrameError> {
        let available = self.buffered_len();
        if available < FRAME_HEADER_LEN {
            return Ok(None);
        }
        let header = &self.buf[self.read_pos..self.read_pos + FRAME_HEADER_LEN];
        let len = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let flags = header[4];
        let effective_limit = max_frame_size.min(MAX_FRAME_SIZE);
        if len > effective_limit {
            return Err(FrameError::TooLarge { size: len });
        }
        let total = FRAME_HEADER_LEN
            .checked_add(len)
            .ok_or(FrameError::TooLarge { size: len })?;
        if available < total {
            return Ok(None);
        }

        let payload_start = self.read_pos + FRAME_HEADER_LEN;
        let payload_end = payload_start + len;
        let payload = self.buf[payload_start..payload_end].to_vec();
        self.read_pos = payload_end;
        self.maybe_compact();
        Ok(Some((flags, payload)))
    }

    /// Attempts to decode the next complete frame from the buffer.
    /// Returns `Ok(None)` if more bytes are needed.
    pub fn try_decode_next<T: DeserializeOwned>(
        &mut self,
        max_frame_size: usize,
    ) -> Result<Option<T>, FrameError> {
        let available = self.buffered_len();
        if available < FRAME_HEADER_LEN {
            return Ok(None);
        }
        let header = &self.buf[self.read_pos..self.read_pos + FRAME_HEADER_LEN];
        let len = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let flags = header[4];
        let effective_limit = max_frame_size.min(MAX_FRAME_SIZE);
        if len > effective_limit {
            return Err(FrameError::TooLarge { size: len });
        }
        let total = FRAME_HEADER_LEN
            .checked_add(len)
            .ok_or(FrameError::TooLarge { size: len })?;
        if available < total {
            return Ok(None);
        }

        let payload_start = self.read_pos + FRAME_HEADER_LEN;
        let payload_end = payload_start + len;
        let value = decode_payload(
            flags,
            &self.buf[payload_start..payload_end],
            effective_limit,
        )?;
        self.read_pos = payload_end;
        self.maybe_compact();
        Ok(Some(value))
    }

    fn maybe_compact(&mut self) {
        if self.read_pos == self.buf.len() {
            self.buf.clear();
            self.read_pos = 0;
            if self.buf.capacity() > Self::SHRINK_THRESHOLD {
                self.buf.shrink_to(Self::COMPACT_THRESHOLD);
            }
        } else if self.read_pos >= Self::COMPACT_THRESHOLD && self.read_pos * 2 >= self.buf.len() {
            let remaining = self.buf.len() - self.read_pos;
            self.buf.copy_within(self.read_pos.., 0);
            self.buf.truncate(remaining);
            self.read_pos = 0;
        }
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.buf.capacity()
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
    read_frame_from_with_limit(reader, MAX_FRAME_SIZE)
}

/// Reads a single framed message from any synchronous reader enforcing an upper
/// payload limit (clamped to `MAX_FRAME_SIZE`) and reading in bounded chunks so
/// a spoofed 5-byte length header cannot pre-allocate gigabytes upfront.
pub fn read_frame_from_with_limit<R: Read, T: DeserializeOwned>(
    reader: &mut R,
    max_frame_size: usize,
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
    let effective_limit = max_frame_size.min(MAX_FRAME_SIZE);
    if len > effective_limit {
        return Err(FrameError::TooLarge { size: len });
    }
    let mut payload = Vec::with_capacity(len.min(64 * 1024));
    reader
        .take(len as u64)
        .read_to_end(&mut payload)
        .map_err(|e| FrameError::Io(e.to_string()))?;
    if payload.len() != len {
        return Err(FrameError::TruncatedPayload {
            expected: len,
            got: payload.len(),
        });
    }
    decode_payload(flags, &payload, effective_limit).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_decoder_shrinks_capacity_after_large_frame() {
        let mut decoder = FrameDecoder::new();
        let big_payload = vec![0x5Au8; FrameDecoder::SHRINK_THRESHOLD + 64 * 1024];
        let encoded = encode_frame(&big_payload, false).expect("encode large frame");
        decoder.push(&encoded);
        assert!(decoder.capacity() > FrameDecoder::SHRINK_THRESHOLD);

        let decoded: Vec<u8> = decoder
            .try_decode_next(MAX_FRAME_SIZE)
            .expect("decode large frame")
            .expect("complete frame");
        assert_eq!(decoded.len(), big_payload.len());
        assert_eq!(decoder.buffered_len(), 0);
        assert!(
            decoder.capacity() <= FrameDecoder::SHRINK_THRESHOLD,
            "expected capacity <= {}, got {}",
            FrameDecoder::SHRINK_THRESHOLD,
            decoder.capacity()
        );
    }
}
