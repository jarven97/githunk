//! Shared URL percent-encoding/decoding and HTTP(S) scheme validation helpers.

use crate::hex::hex_nibble;

/// Percent-decodes a UTF-8 URL component or path segment.
///
/// Returns `None` on truncated or non-hex `%XX` escapes or invalid UTF-8.
pub fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Decodes a form query value (`+` mapped to space), falling back to the
/// normalized input when an escape sequence or UTF-8 payload is invalid.
pub fn percent_decode_form_lossy(input: &str) -> String {
    let normalized = input.replace('+', " ");
    percent_decode(&normalized).unwrap_or(normalized)
}

/// Percent-encodes a single URL path segment or query value (RFC 3986 unreserved
/// characters `A-Z`, `a-z`, `0-9`, `-`, `_`, `.`, `~` pass through unescaped).
pub fn percent_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Returns `true` when `raw` uses an explicit `http://` or `https://` scheme
/// with a non-empty host and no control characters.
pub fn is_safe_http_url(raw: &str) -> bool {
    if raw.chars().any(char::is_control) {
        return false;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Some(rest) = trimmed
        .get(..8)
        .filter(|p| p.eq_ignore_ascii_case("https://"))
        .map(|_| &trimmed[8..])
        .or_else(|| {
            trimmed
                .get(..7)
                .filter(|p| p.eq_ignore_ascii_case("http://"))
                .map(|_| &trimmed[7..])
        })
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !authority.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encode_and_decode_round_trip() {
        let raw = "org/sub repo?a=1&b=2#中文";
        let encoded = percent_encode_component(raw);
        assert_eq!(percent_decode(&encoded).as_deref(), Some(raw));
        assert_eq!(percent_decode("bad%2"), None);
        assert_eq!(percent_decode("bad%ZZ"), None);
        assert_eq!(percent_decode("plain"), Some("plain".to_owned()));
        assert_eq!(percent_decode_form_lossy("hello+world%21"), "hello world!");
        assert_eq!(percent_decode_form_lossy("bad+val%ZZ"), "bad val%ZZ");
    }

    #[test]
    fn is_safe_http_url_accepts_http_and_https_only() {
        assert!(is_safe_http_url("https://example.com/a/b"));
        assert!(is_safe_http_url("HTTP://127.0.0.1:4173"));
        assert!(!is_safe_http_url("javascript:alert(1)"));
        assert!(!is_safe_http_url("file:///etc/passwd"));
        assert!(!is_safe_http_url("https://"));
        assert!(!is_safe_http_url("https://example.com\nX-Inject: 1"));
        assert!(!is_safe_http_url("https://example.com/\n"));
    }
}
