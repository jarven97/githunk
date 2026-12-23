use std::ops::Range;

use githunk_util::hex::{encode_hex_lower, hex_digit_lower, hex_nibble};

pub fn parse_oid(value: &str) -> Option<[u8; 20]> {
    let bytes = value.as_bytes();
    if bytes.len() != 40 {
        return None;
    }
    let mut oid = [0; 20];
    for (index, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
        oid[index] = (hex_nibble(pair[0])? << 4) | hex_nibble(pair[1])?;
    }
    Some(oid)
}

pub fn oid_hex(oid: &[u8; 20]) -> String {
    encode_hex_lower(oid)
}

/// Returns the highlighted prefix range inside a formatted short OID when
/// `query` is an ASCII hexadecimal prefix of `oid`.
pub fn oid_prefix_match_range(
    oid: &[u8; 20],
    short_oid_len: usize,
    query: &str,
) -> Option<Range<usize>> {
    let query = query.trim();
    if query.is_empty() || short_oid_len == 0 || query.len() > 40 {
        return None;
    }
    let query_bytes = query.as_bytes();
    if !query_bytes.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let matches = oid
        .iter()
        .flat_map(|byte| [hex_digit_lower(byte >> 4), hex_digit_lower(byte & 0x0f)])
        .zip(query_bytes.iter())
        .take_while(|(hex, q)| *hex == q.to_ascii_lowercase())
        .count()
        == query_bytes.len();
    if !matches {
        return None;
    }
    let end = query_bytes.len().min(short_oid_len);
    (end > 0).then_some(0..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oid_prefix_match_range_clamps_to_short_oid_and_validates_hex() {
        let mut oid = [0u8; 20];
        oid[0] = 0xab;
        oid[1] = 0xcd;
        oid[2] = 0xef;
        oid[3] = 0x01;
        oid[4] = 0x23;
        assert_eq!(oid_prefix_match_range(&oid, 7, "ABC"), Some(0..3));
        assert_eq!(oid_prefix_match_range(&oid, 7, "abcdef0123"), Some(0..7));
        assert_eq!(oid_prefix_match_range(&oid, 7, "bcdef"), None);
        assert_eq!(oid_prefix_match_range(&oid, 7, "abg"), None);
    }
}
