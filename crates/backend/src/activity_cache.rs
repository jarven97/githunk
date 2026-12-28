//! Shared `GHACT001` binary codec for cached per-commit activity line stats.

use std::collections::HashMap;

use crate::CommitLineStats;

pub const LINE_STATS_CACHE_MAGIC: &[u8; 8] = b"GHACT001";
pub const LINE_STATS_HEADER_BYTES: usize = 16;
pub const LINE_STATS_RECORD_BYTES: usize = 32;

/// Encodes per-commit line statistics into the `GHACT001` binary cache format.
pub fn encode_line_stats_cache(stats: &HashMap<[u8; 20], CommitLineStats>) -> Vec<u8> {
    let mut buffer =
        Vec::with_capacity(LINE_STATS_HEADER_BYTES + stats.len() * LINE_STATS_RECORD_BYTES);
    buffer.extend_from_slice(LINE_STATS_CACHE_MAGIC);
    buffer.extend_from_slice(&(stats.len() as u64).to_le_bytes());
    for (oid, entry) in stats {
        buffer.extend_from_slice(oid);
        buffer.extend_from_slice(&entry.insertions.to_le_bytes());
        buffer.extend_from_slice(&entry.deletions.to_le_bytes());
        buffer.extend_from_slice(&entry.files_changed.to_le_bytes());
    }
    buffer
}

/// Decodes a `GHACT001` binary cache buffer into a map of commit OID to line
/// statistics, returning `None` on magic mismatch, truncation, or trailing bytes.
pub fn decode_line_stats_cache(bytes: &[u8]) -> Option<HashMap<[u8; 20], CommitLineStats>> {
    if bytes.len() < LINE_STATS_HEADER_BYTES || &bytes[..8] != LINE_STATS_CACHE_MAGIC {
        return None;
    }
    let count = usize::try_from(u64::from_le_bytes(bytes[8..16].try_into().ok()?)).ok()?;
    let expected_len =
        LINE_STATS_HEADER_BYTES.checked_add(count.checked_mul(LINE_STATS_RECORD_BYTES)?)?;
    if bytes.len() != expected_len {
        return None;
    }
    let mut map = HashMap::with_capacity(count);
    let (chunks, _) = bytes[LINE_STATS_HEADER_BYTES..].as_chunks::<LINE_STATS_RECORD_BYTES>();
    for chunk in chunks {
        let oid: [u8; 20] = chunk[0..20].try_into().ok()?;
        let insertions = u32::from_le_bytes(chunk[20..24].try_into().ok()?);
        let deletions = u32::from_le_bytes(chunk[24..28].try_into().ok()?);
        let files_changed = u32::from_le_bytes(chunk[28..32].try_into().ok()?);
        map.insert(
            oid,
            CommitLineStats {
                insertions,
                deletions,
                files_changed,
            },
        );
    }
    Some(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_stats_cache_codec_round_trips_and_rejects_corrupt_input() {
        let mut stats = HashMap::new();
        stats.insert(
            [0xAB; 20],
            CommitLineStats {
                insertions: 42,
                deletions: 7,
                files_changed: 3,
            },
        );
        let encoded = encode_line_stats_cache(&stats);
        assert_eq!(&encoded[..8], LINE_STATS_CACHE_MAGIC);
        let decoded = decode_line_stats_cache(&encoded).expect("decode valid");
        assert_eq!(decoded, stats);

        assert!(decode_line_stats_cache(b"BADMAGIC").is_none());
        let mut truncated = encoded.clone();
        truncated.pop();
        assert!(decode_line_stats_cache(&truncated).is_none());
        let mut trailing = encoded;
        trailing.push(0);
        assert!(decode_line_stats_cache(&trailing).is_none());
    }
}
