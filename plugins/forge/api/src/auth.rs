use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[cfg(not(target_family = "wasm"))]
use crate::ForgeError;

/// OAuth token pair returned by Device Flow or Authorization Code + PKCE.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthTokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub token_type: String,
    pub scope: Option<String>,
    /// Unix epoch seconds when `access_token` expires, if known.
    pub expires_at_unix: Option<i64>,
}

impl OAuthTokenSet {
    pub fn is_expired(&self, now_unix: i64) -> bool {
        self.expires_at_unix
            .is_some_and(|exp| now_unix.saturating_add(60) >= exp)
    }
}

/// Public client configuration injected by the host application.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForgeOAuthConfig {
    pub client_id: String,
    pub scopes: Vec<String>,
}

/// Authentication mechanism supported for a given forge host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForgeAuthMethod {
    /// RFC 8628 Device Authorization Grant (e.g. GitHub.com).
    DeviceFlow,
    /// OAuth 2.0 Authorization Code + PKCE over localhost loopback (e.g. GitLab.com).
    PkceLoopback,
    /// Personal Access Token fallback for self-hosted instances with a prefilled
    /// token creation URL.
    PatFallback { create_token_url: String },
}

/// Response from initiating an OAuth 2.0 Device Flow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCodeChallenge {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in_secs: u64,
    pub interval_secs: u64,
}

/// Single poll outcome during OAuth 2.0 Device Flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DevicePollOutcome {
    Pending,
    SlowDown { next_interval_secs: u64 },
    Authorized(OAuthTokenSet),
    Denied,
    Expired,
}

/// PKCE S256 verifier, challenge, and CSRF state generated purely on the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PkceChallenge {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}

impl PkceChallenge {
    /// Generates a fresh PKCE S256 challenge and CSRF state token.
    pub fn generate() -> Self {
        let verifier = generate_urlsafe_entropy(48);
        let state = generate_urlsafe_entropy(24);
        Self::from_verifier_and_state(verifier, state)
    }

    pub fn from_verifier_and_state(verifier: String, state: String) -> Self {
        let digest = Sha256::digest(verifier.as_bytes());
        let challenge = base64_url_nopad(&digest);
        Self {
            verifier,
            challenge,
            state,
        }
    }
}

/// Percent-encodes a single URL query parameter value.
pub fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Builds a canonical secret-store key for a `(provider_id, host)` pair (legacy single-account key).
pub fn secret_key_for_host(provider_id: &str, host: &str) -> String {
    format!(
        "githunk.forge.{}.{}",
        provider_id.trim().to_ascii_lowercase(),
        host.trim().to_ascii_lowercase()
    )
}

/// Builds a canonical secret-store key for a specific `(provider_id, host, account_id)` account.
pub fn secret_key_for_account(provider_id: &str, host: &str, account_id: &str) -> String {
    let safe_id: String = account_id
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!(
        "githunk.forge.{}.{}.{}",
        provider_id.trim().to_ascii_lowercase(),
        host.trim().to_ascii_lowercase(),
        safe_id
    )
}

fn generate_urlsafe_entropy(num_bytes: usize) -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher as _, Hasher as _};

    let mut raw = Vec::with_capacity(num_bytes);
    let mut counter: u64 = 0;
    while raw.len() < num_bytes {
        let state = RandomState::new();
        let mut hasher = state.build_hasher();
        hasher.write_u64(counter);
        counter = counter.wrapping_add(1);
        let word = hasher.finish().to_le_bytes();
        let remain = num_bytes - raw.len();
        raw.extend_from_slice(&word[..remain.min(8)]);
    }
    base64_url_nopad(&raw)
}

fn base64_url_nopad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    let mut chunks = bytes.chunks_exact(3);
    for chunk in &mut chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
    let rem = chunks.remainder();
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        }
        _ => {}
    }
    out
}

/// Native one-shot loopback HTTP listener on `127.0.0.1:<random_port>` for
/// OAuth 2.0 Authorization Code + PKCE callbacks.
#[cfg(not(target_family = "wasm"))]
pub struct LoopbackOAuthListener {
    listener: std::net::TcpListener,
    addr: std::net::SocketAddr,
    redirect_uri: String,
}

#[cfg(not(target_family = "wasm"))]
impl LoopbackOAuthListener {
    pub fn bind() -> Result<Self, ForgeError> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")
            .map_err(|err| ForgeError::Network(format!("failed to bind OAuth loopback: {err}")))?;
        let addr = listener
            .local_addr()
            .map_err(|err| ForgeError::Network(format!("failed to read loopback port: {err}")))?;
        let scheme = "http";
        let redirect_uri = format!("{scheme}://127.0.0.1:{}/callback", addr.port());
        Ok(Self {
            listener,
            addr,
            redirect_uri,
        })
    }

    pub fn local_addr(&self) -> std::net::SocketAddr {
        self.addr
    }

    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// Blocks until an OAuth callback hits `/callback`, ignoring unrelated
    /// browser probes (such as `/favicon.ico` or empty preconnect sockets),
    /// verifies `state`, writes a clean HTML response, and returns `code`.
    pub fn wait_for_code(
        self,
        expected_state: &str,
        timeout: std::time::Duration,
    ) -> Result<String, ForgeError> {
        use std::io::{Read as _, Write as _};

        self.listener
            .set_nonblocking(true)
            .map_err(|err| ForgeError::Network(format!("loopback nonblocking failed: {err}")))?;
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let mut stream = match self.listener.accept() {
                Ok((stream, _)) => stream,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    if std::time::Instant::now() >= deadline {
                        return Err(ForgeError::Network("OAuth authorization timed out".into()));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                }
                Err(err) => {
                    return Err(ForgeError::Network(format!(
                        "OAuth loopback accept failed: {err}"
                    )));
                }
            };

            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let mut buf = [0u8; 4096];
            let n = match stream.read(&mut buf) {
                Ok(0) => continue,
                Ok(n) => n,
                Err(_) => continue,
            };
            let request = String::from_utf8_lossy(&buf[..n]);
            match handle_loopback_request(&request, expected_state) {
                LoopbackRequestOutcome::Ignore { response } => {
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                    continue;
                }
                LoopbackRequestOutcome::Handled { response, result } => {
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                    return result;
                }
            }
        }
    }
}

#[cfg(not(target_family = "wasm"))]
enum LoopbackRequestOutcome {
    Ignore {
        response: &'static str,
    },
    Handled {
        response: String,
        result: Result<String, ForgeError>,
    },
}

#[cfg(not(target_family = "wasm"))]
fn handle_loopback_request(request: &str, expected_state: &str) -> LoopbackRequestOutcome {
    let target = request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("");
    let path = target.split_once('?').map_or(target, |(p, _)| p);
    if path != "/callback" {
        return LoopbackRequestOutcome::Ignore {
            response: "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        };
    }

    let (status_line, html_body, result) = parse_oauth_callback_request(request, expected_state);
    let response = format!(
        "{status_line}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html_body}",
        html_body.len()
    );
    LoopbackRequestOutcome::Handled { response, result }
}

#[cfg(not(target_family = "wasm"))]
fn parse_oauth_callback_request(
    request: &str,
    expected_state: &str,
) -> (&'static str, &'static str, Result<String, ForgeError>) {
    let request_line = request.lines().next().unwrap_or("");
    let target = request_line.split_whitespace().nth(1).unwrap_or("");
    let query = target.split_once('?').map_or("", |(_, q)| q);

    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    let mut oauth_error: Option<String> = None;

    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            match k {
                "code" => code = Some(percent_decode(v)),
                "state" => state = Some(percent_decode(v)),
                "error" => oauth_error = Some(percent_decode(v)),
                _ => {}
            }
        }
    }

    if let Some(err) = oauth_error {
        (
            "HTTP/1.1 400 Bad Request",
            "<html><body><h3>Authorization cancelled</h3><p>You can close this tab and return to GitHunk.</p></body></html>",
            Err(ForgeError::Unauthenticated(format!("OAuth denied: {err}"))),
        )
    } else if state.as_deref() != Some(expected_state) {
        (
            "HTTP/1.1 400 Bad Request",
            "<html><body><h3>Invalid OAuth state</h3><p>Please retry sign-in from GitHunk.</p></body></html>",
            Err(ForgeError::Protocol("OAuth state mismatch".into())),
        )
    } else if let Some(auth_code) = code.filter(|c| !c.is_empty()) {
        (
            "HTTP/1.1 200 OK",
            "<html><body><h3>Connected to GitHunk</h3><p>Authorization complete. You may close this browser tab.</p></body></html>",
            Ok(auth_code),
        )
    } else {
        (
            "HTTP/1.1 400 Bad Request",
            "<html><body><h3>Missing authorization code</h3></body></html>",
            Err(ForgeError::Protocol("OAuth callback missing code".into())),
        )
    }
}

#[cfg(not(target_family = "wasm"))]
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(not(target_family = "wasm"))]
fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_rfc7636_sha256_vector() {
        let pkce = PkceChallenge::from_verifier_and_state(
            "ks02i3jdikdo2k0dkfodf3m39rjfjsdk0wk349rj3jrhf".into(),
            "state-123".into(),
        );
        assert_eq!(
            pkce.challenge,
            "2i0WFA-0AerkjQm4X4oDEhqA17QIAKNjXpagHBXmO_U"
        );
        assert_eq!(pkce.state, "state-123");
    }

    #[test]
    fn token_expiry_respects_safety_margin() {
        let token = OAuthTokenSet {
            access_token: "tok".into(),
            refresh_token: Some("ref".into()),
            token_type: "bearer".into(),
            scope: None,
            expires_at_unix: Some(1_000),
        };
        assert!(!token.is_expired(900));
        assert!(token.is_expired(940));
        assert!(token.is_expired(1_050));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn loopback_callback_parser_validates_state_and_errors() {
        let (status, _, ok) = parse_oauth_callback_request(
            "GET /callback?code=auth_code_99&state=xyz-state HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "xyz-state",
        );
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert_eq!(ok.expect("valid code"), "auth_code_99");

        let (status, _, bad_state) = parse_oauth_callback_request(
            "GET /callback?code=auth_code_99&state=wrong HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "xyz-state",
        );
        assert_eq!(status, "HTTP/1.1 400 Bad Request");
        assert!(matches!(bad_state, Err(ForgeError::Protocol(_))));

        let (_, _, denied) = parse_oauth_callback_request(
            "GET /callback?error=access_denied&state=xyz-state HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "xyz-state",
        );
        assert!(matches!(denied, Err(ForgeError::Unauthenticated(_))));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn loopback_request_handler_ignores_favicon_and_handles_callback() {
        match handle_loopback_request(
            "GET /favicon.ico HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "state-ok",
        ) {
            LoopbackRequestOutcome::Ignore { response } => {
                assert!(response.starts_with("HTTP/1.1 404 Not Found"));
            }
            LoopbackRequestOutcome::Handled { .. } => {
                panic!("favicon probe should be ignored, not handled as OAuth callback");
            }
        }

        match handle_loopback_request(
            "GET /callback?code=real_code_77&state=state-ok HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "state-ok",
        ) {
            LoopbackRequestOutcome::Handled { response, result } => {
                assert!(response.starts_with("HTTP/1.1 200 OK"));
                assert_eq!(result.expect("should accept OAuth code"), "real_code_77");
            }
            LoopbackRequestOutcome::Ignore { .. } => {
                panic!("callback path should be handled");
            }
        }
    }
}
