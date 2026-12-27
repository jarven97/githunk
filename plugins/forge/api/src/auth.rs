use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

use crate::ForgeError;

/// OAuth token pair returned by Device Flow or Authorization Code + PKCE.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthTokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub token_type: String,
    pub scope: Option<String>,
    /// Unix epoch seconds when `access_token` expires, if known.
    pub expires_at_unix: Option<i64>,
}

impl fmt::Debug for OAuthTokenSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthTokenSet")
            .field("access_token", &"<redacted>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .field("token_type", &self.token_type)
            .field("scope", &self.scope)
            .field("expires_at_unix", &self.expires_at_unix)
            .finish()
    }
}

impl OAuthTokenSet {
    pub fn is_expired(&self, now_unix: i64) -> bool {
        self.expires_at_unix
            .is_some_and(|exp| now_unix.saturating_add(60) >= exp)
    }
}

/// Returns the current Unix epoch timestamp in seconds (or `0` before the epoch).
pub fn current_unix_timestamp() -> i64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Converts a relative OAuth `expires_in` TTL in seconds into an absolute Unix epoch timestamp.
pub fn expires_at_unix_from_ttl(expires_in_secs: u64) -> i64 {
    let delta = i64::try_from(expires_in_secs).unwrap_or(i64::MAX);
    current_unix_timestamp().saturating_add(delta)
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
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCodeChallenge {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in_secs: u64,
    pub interval_secs: u64,
}

impl fmt::Debug for DeviceCodeChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceCodeChallenge")
            .field("device_code", &"<redacted>")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("expires_in_secs", &self.expires_in_secs)
            .field("interval_secs", &self.interval_secs)
            .finish()
    }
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
#[derive(Clone, PartialEq, Eq)]
pub struct PkceChallenge {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}

impl fmt::Debug for PkceChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PkceChallenge")
            .field("verifier", &"<redacted>")
            .field("challenge", &self.challenge)
            .field("state", &"<redacted>")
            .finish()
    }
}

impl PkceChallenge {
    /// Generates a fresh PKCE S256 challenge and CSRF state token using the OS/browser CSPRNG.
    pub fn try_generate() -> Result<Self, ForgeError> {
        let verifier = generate_urlsafe_entropy(48)?;
        let state = generate_urlsafe_entropy(24)?;
        Ok(Self::from_verifier_and_state(verifier, state))
    }

    /// Generates a fresh PKCE S256 challenge and CSRF state token.
    pub fn generate() -> Self {
        Self::try_generate().expect("CSPRNG unavailable for OAuth PKCE entropy")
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
    githunk_util::url::percent_encode_component(input)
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
        "forge.{}.{}.{}",
        provider_id.trim().to_ascii_lowercase(),
        host.trim().to_ascii_lowercase(),
        safe_id
    )
}

#[cfg(not(target_family = "wasm"))]
fn generate_urlsafe_entropy(num_bytes: usize) -> Result<String, ForgeError> {
    let mut raw = vec![0u8; num_bytes];
    getrandom::fill(&mut raw)
        .map_err(|e| ForgeError::Network(format!("OS CSPRNG unavailable for OAuth PKCE: {e}")))?;
    Ok(base64_url_nopad(&raw))
}

#[cfg(target_family = "wasm")]
fn generate_urlsafe_entropy(num_bytes: usize) -> Result<String, ForgeError> {
    use js_sys::{Function, Reflect, Uint8Array};

    let global = js_sys::global();
    let crypto = Reflect::get(&global, &"crypto".into())
        .map_err(|_| ForgeError::Network("browser crypto.getRandomValues unavailable".into()))?;
    let get_random_values = Reflect::get(&crypto, &"getRandomValues".into())
        .map_err(|_| ForgeError::Network("browser crypto.getRandomValues unavailable".into()))?;
    if !get_random_values.is_function() {
        return Err(ForgeError::Network(
            "browser crypto.getRandomValues not callable".into(),
        ));
    }
    let func: Function = get_random_values.into();
    let buf = Uint8Array::new_with_length(num_bytes as u32);
    func.call1(&crypto, &buf)
        .map_err(|_| ForgeError::Network("browser crypto.getRandomValues failed".into()))?;
    Ok(base64_url_nopad(&buf.to_vec()))
}

fn base64_url_nopad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    let (chunks, rem) = bytes.as_chunks::<3>();
    for chunk in chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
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
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= usize::from(x ^ y);
    }
    diff == 0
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
    if matches!(&result, Err(ForgeError::Protocol(msg)) if msg == "OAuth state mismatch") {
        return LoopbackRequestOutcome::Ignore {
            response: "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: 95\r\nConnection: close\r\n\r\n<html><body><h3>Invalid OAuth state</h3><p>Please retry sign-in from GitHunk.</p></body></html>",
        };
    }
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

    let state_matches = state
        .as_deref()
        .is_some_and(|s| constant_time_eq(s.as_bytes(), expected_state.as_bytes()));
    if !state_matches {
        (
            "HTTP/1.1 400 Bad Request",
            "<html><body><h3>Invalid OAuth state</h3><p>Please retry sign-in from GitHunk.</p></body></html>",
            Err(ForgeError::Protocol("OAuth state mismatch".into())),
        )
    } else if let Some(err) = oauth_error {
        (
            "HTTP/1.1 400 Bad Request",
            "<html><body><h3>Authorization cancelled</h3><p>You can close this tab and return to GitHunk.</p></body></html>",
            Err(ForgeError::Unauthenticated(format!("OAuth denied: {err}"))),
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

pub(crate) use githunk_util::url::percent_decode as percent_decode_strict;

#[cfg(not(target_family = "wasm"))]
fn percent_decode(input: &str) -> String {
    githunk_util::url::percent_decode_form_lossy(input)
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
            "GET /callback?code=fake&state=wrong HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "state-ok",
        ) {
            LoopbackRequestOutcome::Ignore { response } => {
                assert!(response.starts_with("HTTP/1.1 400 Bad Request"));
            }
            LoopbackRequestOutcome::Handled { .. } => {
                panic!("mismatched OAuth state must not abort the loopback listener");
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

    #[test]
    fn expires_at_unix_from_ttl_produces_future_epoch_timestamp() {
        let now = current_unix_timestamp();
        let exp = expires_at_unix_from_ttl(3600);
        assert!(exp >= now + 3599);
        let token = OAuthTokenSet {
            access_token: "tok".into(),
            refresh_token: None,
            token_type: "bearer".into(),
            scope: None,
            expires_at_unix: Some(exp),
        };
        assert!(!token.is_expired(now));
        assert!(token.is_expired(exp));
    }
}
