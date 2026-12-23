//! Low-level hexadecimal nibble and byte-slice encoding/decoding helpers.

#[inline]
pub const fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[inline]
pub const fn hex_digit_lower(nibble: u8) -> u8 {
    let v = nibble & 0x0f;
    if v < 10 { b'0' + v } else { b'a' + v - 10 }
}

pub fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(hex_digit_lower(byte >> 4) as char);
        out.push(hex_digit_lower(byte & 0x0f) as char);
    }
    out
}

pub fn decode_hex(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip_and_validation() {
        assert_eq!(hex_nibble(b'0'), Some(0));
        assert_eq!(hex_nibble(b'9'), Some(9));
        assert_eq!(hex_nibble(b'a'), Some(10));
        assert_eq!(hex_nibble(b'F'), Some(15));
        assert_eq!(hex_nibble(b'g'), None);

        assert_eq!(hex_digit_lower(0), b'0');
        assert_eq!(hex_digit_lower(9), b'9');
        assert_eq!(hex_digit_lower(10), b'a');
        assert_eq!(hex_digit_lower(15), b'f');

        let bytes = [0x00, 0x0a, 0xde, 0xad, 0xbe, 0xef];
        let encoded = encode_hex_lower(&bytes);
        assert_eq!(encoded, "000adeadbeef");
        assert_eq!(decode_hex(&encoded).as_deref(), Some(&bytes[..]));
        assert_eq!(decode_hex("000ADEADBEEF").as_deref(), Some(&bytes[..]));
        assert_eq!(decode_hex("abc"), None);
        assert_eq!(decode_hex("zz"), None);
    }
}
