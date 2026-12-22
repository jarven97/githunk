use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

pub const SESSION_COOKIE_NAME: &str = "githunk_session";
const TOKEN_BYTES: usize = 32;
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);
const RATE_LIMIT_MAX_FAILURES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAuthToken {
    pub token: Option<String>,
    pub generated: bool,
}

/// Generates a 256-bit cryptographically secure hex connection token using the OS CSPRNG.
pub fn generate_connection_token() -> Result<String> {
    let mut bytes = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes)
        .map_err(|e| anyhow::anyhow!("failed generating random token: {e}"))?;
    let mut out = String::with_capacity(TOKEN_BYTES * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(out)
}

/// Loads a connection token from a file (mirroring VS Code's `--connection-token-file`),
/// keeping secrets out of process command lines (`ps aux`).
pub fn load_token_file(path: &Path) -> Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            let mode = meta.permissions().mode() & 0o777;
            if mode & 0o077 != 0 {
                log::warn!(
                    "auth token file {} has overly permissive mode {:04o}; recommend chmod 0600",
                    path.display(),
                    mode
                );
            }
        }
    }
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read auth token file {}", path.display()))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("auth token file {} is empty", path.display());
    }
    validate_token_syntax(trimmed)?;
    Ok(trimmed.to_owned())
}

fn validate_token_syntax(token: &str) -> Result<()> {
    if token
        .chars()
        .any(|ch| ch == ';' || ch.is_whitespace() || ch.is_control())
    {
        bail!("connection token cannot contain ';', whitespace, or control characters");
    }
    Ok(())
}

/// Resolves the Web server connection token following VS Code Server defaults:
/// - Rejects `--auth-token` and `--auth-token-file` together.
/// - Refuses `--without-connection-token` on non-loopback listen addresses.
/// - Generates a random 256-bit connection token when neither flag is supplied.
pub fn resolve_web_auth_token(
    listen: SocketAddr,
    auth_token: Option<String>,
    auth_token_file: Option<&Path>,
    without_connection_token: bool,
) -> Result<ResolvedAuthToken> {
    if auth_token.is_some() && auth_token_file.is_some() {
        bail!("--auth-token and --auth-token-file cannot be used together");
    }
    if without_connection_token {
        if auth_token.is_some() || auth_token_file.is_some() {
            bail!(
                "--without-connection-token cannot be combined with --auth-token or --auth-token-file"
            );
        }
        if !listen.ip().is_loopback() {
            bail!(
                "refusing to start without a connection token on non-loopback address {listen}; \
                 provide --auth-token / --auth-token-file or omit --without-connection-token"
            );
        }
        return Ok(ResolvedAuthToken {
            token: None,
            generated: false,
        });
    }

    if let Some(path) = auth_token_file {
        return Ok(ResolvedAuthToken {
            token: Some(load_token_file(path)?),
            generated: false,
        });
    }
    if let Some(tok) = auth_token {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            bail!("--auth-token cannot be empty");
        }
        validate_token_syntax(trimmed)?;
        return Ok(ResolvedAuthToken {
            token: Some(trimmed.to_owned()),
            generated: false,
        });
    }

    Ok(ResolvedAuthToken {
        token: Some(generate_connection_token()?),
        generated: true,
    })
}

/// Resolves the optional UDS daemon auth token (`--auth-token` or `--auth-token-file`).
pub fn resolve_daemon_auth_token(
    auth_token: Option<String>,
    auth_token_file: Option<&Path>,
) -> Result<Option<String>> {
    if auth_token.is_some() && auth_token_file.is_some() {
        bail!("--auth-token and --auth-token-file cannot be used together");
    }
    if let Some(path) = auth_token_file {
        return Ok(Some(load_token_file(path)?));
    }
    if let Some(tok) = auth_token {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            bail!("--auth-token cannot be empty");
        }
        return Ok(Some(trimmed.to_owned()));
    }
    Ok(None)
}

const RATE_LIMIT_MAX_TRACKED_KEYS: usize = 4096;

/// Sliding-window failed-authentication rate limiter keyed by client address.
/// Bounds tracked keys to prevent memory exhaustion under spoofed client keys.
#[derive(Clone, Debug)]
pub struct AuthRateLimiter {
    window: Duration,
    max_failures: usize,
    max_tracked_keys: usize,
    entries: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
}

impl Default for AuthRateLimiter {
    fn default() -> Self {
        Self::new(RATE_LIMIT_WINDOW, RATE_LIMIT_MAX_FAILURES)
    }
}

impl AuthRateLimiter {
    pub fn new(window: Duration, max_failures: usize) -> Self {
        Self::with_capacity(window, max_failures, RATE_LIMIT_MAX_TRACKED_KEYS)
    }

    pub fn with_capacity(window: Duration, max_failures: usize, max_tracked_keys: usize) -> Self {
        Self {
            window,
            max_failures,
            max_tracked_keys: max_tracked_keys.max(1),
            entries: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Returns `true` if the caller is currently allowed to attempt authentication.
    pub fn check_allowed(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let Some(queue) = map.get_mut(key) else {
            return true;
        };
        prune_old(queue, now, self.window);
        if queue.is_empty() {
            map.remove(key);
            return true;
        }
        queue.len() < self.max_failures
    }

    /// Records a failed authentication attempt for `key`.
    pub fn record_failure(&self, key: &str) {
        let now = Instant::now();
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if !map.contains_key(key) && map.len() >= self.max_tracked_keys {
            evict_stale_or_oldest(&mut map, now, self.window, self.max_tracked_keys);
        }
        let queue = map.entry(key.to_owned()).or_default();
        prune_old(queue, now, self.window);
        queue.push_back(now);
    }

    /// Clears recorded failures for `key` after a successful authentication.
    pub fn clear(&self, key: &str) {
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(key);
    }

    #[cfg(test)]
    pub fn tracked_key_count(&self) -> usize {
        self.entries.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

fn evict_stale_or_oldest(
    map: &mut HashMap<String, VecDeque<Instant>>,
    now: Instant,
    window: Duration,
    max_keys: usize,
) {
    map.retain(|_, queue| {
        prune_old(queue, now, window);
        !queue.is_empty()
    });
    while map.len() >= max_keys {
        let oldest_key = map
            .iter()
            .min_by_key(|(_, q)| q.back().copied())
            .map(|(k, _)| k.clone());
        match oldest_key {
            Some(k) => {
                map.remove(&k);
            }
            None => break,
        }
    }
}

fn prune_old(queue: &mut VecDeque<Instant>, now: Instant, window: Duration) {
    while let Some(&front) = queue.front() {
        if now.saturating_duration_since(front) >= window {
            queue.pop_front();
        } else {
            break;
        }
    }
}

/// Extracts a named cookie value from an HTTP `Cookie` header.
pub fn extract_cookie_value<'a>(cookie_header: &'a str, name: &str) -> Option<&'a str> {
    for part in cookie_header.split(';') {
        if let Some((k, v)) = part.trim().split_once('=')
            && k.trim() == name
        {
            let value = v.trim();
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

pub fn build_session_cookie(token: &str, secure: bool) -> String {
    let mut cookie = format!("{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Strict; Path=/");
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

pub fn build_clear_session_cookie(secure: bool) -> String {
    let mut cookie =
        format!("{SESSION_COOKIE_NAME}=; Max-Age=0; HttpOnly; SameSite=Strict; Path=/");
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

const MAX_WEB_SESSIONS: usize = 1024;
const WEB_SESSION_TTL: Duration = Duration::from_secs(24 * 60 * 60);

/// Bounded, revocable, expiring in-memory session store for Web Cookie auth.
/// Keeps raw static connection tokens out of browser cookies and ensures
/// `POST /api/logout` immediately invalidates the session server-side.
#[derive(Clone, Debug)]
pub struct WebSessionStore {
    ttl: Duration,
    max_sessions: usize,
    sessions: Arc<Mutex<HashMap<String, Instant>>>,
}

impl Default for WebSessionStore {
    fn default() -> Self {
        Self::new(WEB_SESSION_TTL, MAX_WEB_SESSIONS)
    }
}

impl WebSessionStore {
    pub fn new(ttl: Duration, max_sessions: usize) -> Self {
        Self {
            ttl,
            max_sessions: max_sessions.max(1),
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn issue(&self) -> Result<String> {
        let id = generate_connection_token()?;
        let now = Instant::now();
        let expires_at = now + self.ttl;
        let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= self.max_sessions {
            map.retain(|_, exp| *exp > now);
            while map.len() >= self.max_sessions {
                let oldest = map
                    .iter()
                    .min_by_key(|(_, exp)| **exp)
                    .map(|(k, _)| k.clone());
                match oldest {
                    Some(k) => {
                        map.remove(&k);
                    }
                    None => break,
                }
            }
        }
        map.insert(id.clone(), expires_at);
        Ok(id)
    }

    pub fn validate(&self, session_id: &str) -> bool {
        let now = Instant::now();
        let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let Some(&exp) = map.get(session_id) else {
            return false;
        };
        if exp <= now {
            map.remove(session_id);
            return false;
        }
        true
    }

    pub fn revoke(&self, session_id: &str) -> bool {
        let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(session_id).is_some()
    }
}
