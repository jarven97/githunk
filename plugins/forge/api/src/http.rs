use std::fmt;
use std::future::Future;
use std::pin::Pin;

use crate::ForgeError;

pub type ForgeFuture<T> = Pin<Box<dyn Future<Output = Result<T, ForgeError>> + 'static>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl HttpMethod {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ForgeHttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

impl fmt::Debug for ForgeHttpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted_headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(k, v)| {
                let lower = k.to_ascii_lowercase();
                let is_secret = matches!(
                    lower.as_str(),
                    "authorization" | "private-token" | "cookie" | "set-cookie" | "x-api-key"
                );
                (
                    k.as_str(),
                    if is_secret { "<redacted>" } else { v.as_str() },
                )
            })
            .collect();
        f.debug_struct("ForgeHttpRequest")
            .field("method", &self.method)
            .field("url", &crate::http_log::redact_url_for_log(&self.url))
            .field("headers", &redacted_headers)
            .field("body_len", &self.body.as_ref().map(String::len))
            .finish()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForgeHttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl ForgeHttpResponse {
    /// Looks up the first response header matching `name` (ASCII case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Parses an RFC 5988 `Link` response header and returns the URL for `rel="next"`.
    pub fn next_link_url(&self) -> Option<String> {
        let link_header = self.header("link")?;
        parse_link_header_rel(link_header, "next")
    }
}

/// Extracts the target URL for `target_rel` from an HTTP `Link` header value.
pub fn parse_link_header_rel(header_value: &str, target_rel: &str) -> Option<String> {
    for part in header_value.split(',') {
        let mut segments = part.split(';');
        let url_part = segments.next()?.trim();
        let url = url_part.strip_prefix('<')?.strip_suffix('>')?.trim();
        if url.is_empty() {
            continue;
        }
        for param in segments {
            let Some((key, raw_val)) = param.split_once('=') else {
                continue;
            };
            if !key.trim().eq_ignore_ascii_case("rel") {
                continue;
            }
            let val = raw_val.trim().trim_matches('"');
            if val
                .split_whitespace()
                .any(|r| r.eq_ignore_ascii_case(target_rel))
            {
                return Some(url.to_owned());
            }
        }
    }
    None
}

/// Pluggable HTTP transport used by forge providers.
///
/// Decoupling transport allows desktop hosts to use native `curl` (inheriting
/// OS certificates and proxy config without bloating the binary), Web hosts to
/// plug in `fetch`/server-proxied HTTP, and unit tests to inject deterministic
/// mocks with zero network access.
pub trait ForgeHttpTransport: Send + Sync + 'static {
    fn send(&self, request: ForgeHttpRequest) -> ForgeFuture<ForgeHttpResponse>;
}

/// Extracts a concise human-readable error message from a GitHub/GitLab API
/// response body (parsing JSON `message` / `error_description` / `error`
/// fields before falling back to raw text) and truncates safely on char
/// boundaries.
pub(crate) fn extract_error_detail(body: &str) -> String {
    let trimmed = body.trim();
    let extracted = serde_json::from_str::<serde_json::Value>(trimmed)
        .ok()
        .and_then(|value| {
            for key in ["message", "error_description", "error"] {
                if let Some(text) = value.get(key).and_then(|v| v.as_str()) {
                    let text = text.trim();
                    if !text.is_empty() {
                        return Some(text.to_owned());
                    }
                }
            }
            None
        })
        .unwrap_or_else(|| trimmed.to_owned());

    const MAX_CHARS: usize = 240;
    if extracted.chars().count() > MAX_CHARS {
        let prefix: String = extracted.chars().take(MAX_CHARS).collect();
        format!("{prefix}...")
    } else {
        extracted
    }
}

/// Ensures an HTTP response has a 2xx status code, otherwise mapping it via
/// [`map_http_error`].
pub fn ensure_success(host: &str, response: &ForgeHttpResponse) -> Result<(), ForgeError> {
    if (200..300).contains(&response.status) {
        Ok(())
    } else {
        Err(map_http_error(host, response))
    }
}

/// Builds a standard JSON-accepting form-urlencoded POST request for OAuth flows.
pub fn build_form_post_request(url: String, body: String) -> ForgeHttpRequest {
    ForgeHttpRequest {
        method: HttpMethod::Post,
        url,
        headers: vec![
            ("Accept".into(), "application/json".into()),
            (
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            ),
            ("User-Agent".into(), "GitHunk".into()),
        ],
        body: Some(body),
    }
}

/// Maps common HTTP error status codes returned by GitHub/GitLab APIs into
/// structured [`ForgeError`] variants.
pub fn map_http_error(host: &str, response: &ForgeHttpResponse) -> ForgeError {
    let snippet = extract_error_detail(&response.body);
    match response.status {
        401 => ForgeError::Unauthenticated(host.to_owned()),
        403 => {
            if snippet.to_ascii_lowercase().contains("rate limit") {
                ForgeError::RateLimited(snippet)
            } else {
                ForgeError::Forbidden(snippet)
            }
        }
        404 => ForgeError::NotFound(snippet),
        429 => ForgeError::RateLimited(snippet),
        status => ForgeError::Network(format!("HTTP {status}: {snippet}")),
    }
}

/// Native `curl`-backed [`ForgeHttpTransport`].
///
/// Sensitive headers (such as `Authorization` and `PRIVATE-TOKEN`) are passed
/// over stdin via `-K -` rather than argv so credentials never appear in
/// process listings.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Copy, Debug, Default)]
pub struct CurlHttpTransport {
    timeout_secs: u64,
}

#[cfg(not(target_family = "wasm"))]
impl CurlHttpTransport {
    pub const fn new() -> Self {
        Self { timeout_secs: 20 }
    }

    pub const fn with_timeout_secs(timeout_secs: u64) -> Self {
        Self { timeout_secs }
    }
}

#[cfg(not(target_family = "wasm"))]
fn curl_command() -> std::process::Command {
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("/usr/bin/curl");
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt as _;
        let system = std::env::var_os("SystemRoot").map(std::path::PathBuf::from);
        let exe = system
            .map(|root| root.join("System32").join("curl.exe"))
            .unwrap_or_else(|| std::path::PathBuf::from("curl.exe"));
        let mut cmd = std::process::Command::new(exe);
        cmd.creation_flags(0x0800_0000);
        cmd
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let cmd = std::process::Command::new("curl");
    #[cfg(target_os = "macos")]
    {
        for name in [
            "MallocStackLogging",
            "MallocStackLoggingNoCompact",
            "MallocStackLoggingLite",
            "MallocStackLoggingDirectory",
        ] {
            cmd.env_remove(name);
        }
    }
    cmd
}

#[cfg(not(target_family = "wasm"))]
const MAX_CONCURRENT_FORGE_HTTP: usize = 8;

#[cfg(not(target_family = "wasm"))]
struct HttpSlotGuard {
    active: &'static std::sync::Mutex<usize>,
    cv: &'static std::sync::Condvar,
}

#[cfg(not(target_family = "wasm"))]
impl HttpSlotGuard {
    fn acquire(
        active: &'static std::sync::Mutex<usize>,
        cv: &'static std::sync::Condvar,
        max: usize,
    ) -> Self {
        let mut count = active.lock().unwrap_or_else(|e| e.into_inner());
        while *count >= max {
            count = cv.wait(count).unwrap_or_else(|e| e.into_inner());
        }
        *count += 1;
        Self { active, cv }
    }
}

#[cfg(not(target_family = "wasm"))]
impl Drop for HttpSlotGuard {
    fn drop(&mut self) {
        let mut count = self.active.lock().unwrap_or_else(|e| e.into_inner());
        *count = count.saturating_sub(1);
        self.cv.notify_one();
    }
}

#[cfg(not(target_family = "wasm"))]
static FORGE_HTTP_ACTIVE: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
#[cfg(not(target_family = "wasm"))]
static FORGE_HTTP_CV: std::sync::Condvar = std::sync::Condvar::new();

#[cfg(not(target_family = "wasm"))]
static FORGE_BINARY_ACTIVE: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
#[cfg(not(target_family = "wasm"))]
static FORGE_BINARY_CV: std::sync::Condvar = std::sync::Condvar::new();
#[cfg(not(target_family = "wasm"))]
const MAX_CONCURRENT_BINARY_HTTP: usize = 4;

#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Default)]
struct CurlCancelHandle {
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    child_pid: std::sync::Arc<std::sync::Mutex<Option<u32>>>,
}

#[cfg(not(target_family = "wasm"))]
impl CurlCancelHandle {
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(std::sync::atomic::Ordering::Acquire)
    }

    fn set_pid(&self, pid: Option<u32>) {
        let mut guard = self.child_pid.lock().unwrap_or_else(|e| e.into_inner());
        *guard = pid;
    }

    fn clear_before_wait(&self) {
        let mut guard = self.child_pid.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }

    fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
        // Hold the lock across kill so the worker thread cannot call `wait()`
        // and allow the OS to recycle this PID while `kill` is executing.
        let mut guard = self.child_pid.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pid) = guard.take() {
            kill_pid(pid);
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn kill_pid(pid: u32) {
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .creation_flags(0x0800_0000)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

/// Fetches a bounded binary payload (e.g. avatar image) via the hardened
/// system `curl` binary with `--disable`, strict `--proto`/`--proto-redir`,
/// redirect limit, timeout, max-filesize, and bounded concurrency.
#[cfg(not(target_family = "wasm"))]
pub fn fetch_binary_via_curl(
    url: &str,
    timeout_secs: u64,
    max_bytes: usize,
) -> Result<Vec<u8>, ForgeError> {
    use std::process::Stdio;

    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return Err(ForgeError::Network(
            "binary fetch requires an explicit https:// URL".into(),
        ));
    }
    let _slot = HttpSlotGuard::acquire(
        &FORGE_BINARY_ACTIVE,
        &FORGE_BINARY_CV,
        MAX_CONCURRENT_BINARY_HTTP,
    );
    let proto_args = ["--proto", "=https", "--proto-redir", "=https"];
    let mut child = curl_command()
        .arg("--disable")
        .args(["-fsSL", "--max-redirs", "5"])
        .args(proto_args)
        .args([
            "--max-time",
            &timeout_secs.to_string(),
            "--max-filesize",
            &max_bytes.to_string(),
            "--",
            trimmed,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| ForgeError::Network(format!("failed to spawn curl: {err}")))?;

    let (bytes, truncated) = match child.stdout.take() {
        Some(pipe) => read_capped(pipe, max_bytes)
            .map_err(|err| ForgeError::Network(format!("failed to read curl stdout: {err}")))?,
        None => (Vec::new(), false),
    };
    if truncated {
        let _ = child.kill();
        let _ = child.wait();
        return Err(ForgeError::Network("binary payload exceeded limit".into()));
    }
    let status = child
        .wait()
        .map_err(|err| ForgeError::Network(format!("curl execution failed: {err}")))?;
    if !status.success() {
        return Err(ForgeError::Network(format!(
            "curl exited with status {status}"
        )));
    }
    Ok(bytes)
}

#[cfg(not(target_family = "wasm"))]
fn escape_curl_config_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' | '\n' => out.push(' '),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[cfg(not(target_family = "wasm"))]
fn curl_proto_args(url: &str) -> [&'static str; 4] {
    let trimmed = url.trim();
    let is_explicit_http = trimmed
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"));
    if is_explicit_http {
        ["--proto", "=https,http", "--proto-redir", "=https,http"]
    } else {
        ["--proto", "=https", "--proto-redir", "=https"]
    }
}

/// Maximum HTTP response payload accepted from `curl` (16 MiB).
#[cfg(not(target_family = "wasm"))]
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum stderr capture from `curl` (64 KiB).
#[cfg(not(target_family = "wasm"))]
const MAX_STDERR_BYTES: usize = 64 * 1024;

#[cfg(not(target_family = "wasm"))]
fn read_capped<R: std::io::Read>(reader: R, max_bytes: usize) -> std::io::Result<(Vec<u8>, bool)> {
    use std::io::Read as _;

    let mut buf = Vec::new();
    let mut limited = reader.take(max_bytes.saturating_add(1) as u64);
    limited.read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        buf.truncate(max_bytes);
        Ok((buf, true))
    } else {
        Ok((buf, false))
    }
}

#[cfg(not(target_family = "wasm"))]
fn send_via_curl_blocking(
    timeout_secs: u64,
    request: ForgeHttpRequest,
    cancel: &CurlCancelHandle,
) -> Result<ForgeHttpResponse, ForgeError> {
    use std::io::Write as _;
    use std::process::Stdio;

    if cancel.is_cancelled() {
        return Err(ForgeError::Network("request cancelled".into()));
    }
    let _slot = HttpSlotGuard::acquire(
        &FORGE_HTTP_ACTIVE,
        &FORGE_HTTP_CV,
        MAX_CONCURRENT_FORGE_HTTP,
    );
    if cancel.is_cancelled() {
        return Err(ForgeError::Network("request cancelled".into()));
    }

    let mut config = String::new();
    config.push_str("silent\nshow-error\ninclude\n");
    config.push_str(&format!("max-time = {timeout_secs}\n"));
    config.push_str(&format!("max-filesize = {MAX_RESPONSE_BYTES}\n"));
    config.push_str(&format!("request = {}\n", request.method.as_str()));
    config.push_str(&format!(
        "url = {}\n",
        escape_curl_config_value(&request.url)
    ));
    for (k, v) in &request.headers {
        let header_line = format!("{k}: {v}");
        config.push_str(&format!(
            "header = {}\n",
            escape_curl_config_value(&header_line)
        ));
    }
    if let Some(body) = &request.body {
        config.push_str(&format!("data-raw = {}\n", escape_curl_config_value(body)));
    }

    let proto_args = curl_proto_args(&request.url);
    let mut child = curl_command()
        .arg("--disable")
        .args(proto_args)
        .args(["-K", "-", "-w", "\n%{http_code}"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| ForgeError::Network(format!("failed to spawn curl: {err}")))?;

    cancel.set_pid(Some(child.id()));
    if cancel.is_cancelled() {
        cancel.clear_before_wait();
        let _ = child.kill();
        let _ = child.wait();
        return Err(ForgeError::Network("request cancelled".into()));
    }

    if let Some(mut stdin) = child.stdin.take()
        && let Err(err) = stdin.write_all(config.as_bytes())
    {
        cancel.clear_before_wait();
        let _ = child.kill();
        let _ = child.wait();
        return Err(ForgeError::Network(format!(
            "failed to write curl config: {err}"
        )));
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stderr_handle = std::thread::spawn(move || {
        stderr_pipe
            .map(|pipe| read_capped(pipe, MAX_STDERR_BYTES))
            .transpose()
    });
    let (stdout_bytes, stdout_truncated) = match stdout_pipe {
        Some(pipe) => match read_capped(pipe, MAX_RESPONSE_BYTES) {
            Ok(res) => res,
            Err(err) => {
                cancel.clear_before_wait();
                let _ = child.kill();
                let _ = child.wait();
                let _ = stderr_handle.join();
                return Err(ForgeError::Network(format!(
                    "failed to read curl stdout: {err}"
                )));
            }
        },
        None => (Vec::new(), false),
    };
    if stdout_truncated {
        cancel.clear_before_wait();
        let _ = child.kill();
        let _ = child.wait();
        let _ = stderr_handle.join();
        return Err(ForgeError::Network(format!(
            "response body exceeded maximum allowed size ({MAX_RESPONSE_BYTES} bytes)"
        )));
    }
    // Clear PID while holding the cancel lock *before* reaping the child so
    // `cancel()` can never signal a recycled OS PID.
    cancel.clear_before_wait();
    let status_exit = child
        .wait()
        .map_err(|err| ForgeError::Network(format!("curl execution failed: {err}")))?;
    let stderr_bytes = stderr_handle
        .join()
        .ok()
        .and_then(|res| res.ok())
        .flatten()
        .map(|(bytes, _)| bytes)
        .unwrap_or_default();

    if !status_exit.success() {
        let stderr = String::from_utf8_lossy(&stderr_bytes).trim().to_owned();
        return Err(ForgeError::Network(if stderr.is_empty() {
            format!("curl exited with status {status_exit}")
        } else {
            stderr
        }));
    }

    let raw = String::from_utf8_lossy(&stdout_bytes);
    parse_curl_included_response(&raw)
}

#[cfg(not(target_family = "wasm"))]
fn split_http_header_block(input: &str) -> Option<(&str, &str)> {
    let crlf = input.find("\r\n\r\n").map(|i| (i, 4));
    let lf = input.find("\n\n").map(|i| (i, 2));
    let (idx, sep_len) = match (crlf, lf) {
        (Some(a), Some(b)) => {
            if a.0 <= b.0 {
                a
            } else {
                b
            }
        }
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return None,
    };
    Some((&input[..idx], &input[idx + sep_len..]))
}

#[cfg(not(target_family = "wasm"))]
fn parse_curl_included_response(raw: &str) -> Result<ForgeHttpResponse, ForgeError> {
    let (content, code_str) = raw.rsplit_once('\n').ok_or_else(|| {
        ForgeError::Protocol("curl output missing trailing HTTP status code".into())
    })?;
    let status = code_str.trim().parse::<u16>().map_err(|err| {
        ForgeError::Protocol(format!("invalid HTTP status code '{code_str}': {err}"))
    })?;

    let mut rest = content;
    let mut headers = Vec::new();
    while rest.starts_with("HTTP/") {
        let Some((header_block, after)) = split_http_header_block(rest) else {
            break;
        };
        let mut parsed = Vec::new();
        for line in header_block.lines().skip(1) {
            let line = line.trim_end_matches('\r');
            if let Some((name, value)) = line.split_once(':') {
                let name = name.trim();
                if !name.is_empty() {
                    parsed.push((name.to_owned(), value.trim().to_owned()));
                }
            }
        }
        headers = parsed;
        rest = after;
    }

    Ok(ForgeHttpResponse {
        status,
        headers,
        body: rest.to_owned(),
    })
}

#[cfg(not(target_family = "wasm"))]
struct BlockingThreadFuture<T: Send + 'static> {
    state: std::sync::Arc<std::sync::Mutex<(Option<T>, Option<std::task::Waker>)>>,
    cancel: Option<CurlCancelHandle>,
    completed: bool,
}

#[cfg(not(target_family = "wasm"))]
impl<T: Send + 'static> Drop for BlockingThreadFuture<T> {
    fn drop(&mut self) {
        if !self.completed
            && let Some(cancel) = &self.cancel
        {
            cancel.cancel();
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
impl<T: Send + 'static> BlockingThreadFuture<T> {
    fn spawn<F>(
        thread_name: &str,
        cancel: Option<CurlCancelHandle>,
        on_spawn_err: impl FnOnce(std::io::Error) -> T,
        f: F,
    ) -> Self
    where
        F: FnOnce() -> T + Send + 'static,
    {
        let state: std::sync::Arc<std::sync::Mutex<(Option<T>, Option<std::task::Waker>)>> =
            std::sync::Arc::new(std::sync::Mutex::new((None, None)));
        let bg_state = std::sync::Arc::clone(&state);
        let spawn_res = std::thread::Builder::new()
            .name(thread_name.to_owned())
            .spawn(move || {
                let value = f();
                let waker = if let Ok(mut guard) = bg_state.lock() {
                    guard.0 = Some(value);
                    guard.1.take()
                } else {
                    None
                };
                if let Some(waker) = waker {
                    waker.wake();
                }
            });
        let completed = if let Err(err) = spawn_res {
            let value = on_spawn_err(err);
            if let Ok(mut guard) = state.lock() {
                guard.0 = Some(value);
            }
            false
        } else {
            false
        };
        Self {
            state,
            cancel,
            completed,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
impl<T: Send + 'static> std::future::Future for BlockingThreadFuture<T> {
    type Output = T;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(value) = guard.0.take() {
            drop(guard);
            self.completed = true;
            return std::task::Poll::Ready(value);
        }
        guard.1 = Some(cx.waker().clone());
        std::task::Poll::Pending
    }
}

#[cfg(not(target_family = "wasm"))]
type ForgeHttpJob = Box<dyn FnOnce() + Send + 'static>;

#[cfg(not(target_family = "wasm"))]
fn forge_http_pool_sender() -> &'static std::sync::mpsc::Sender<ForgeHttpJob> {
    use std::sync::{Arc, Mutex, OnceLock, mpsc};

    static SENDER: OnceLock<mpsc::Sender<ForgeHttpJob>> = OnceLock::new();
    SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<ForgeHttpJob>();
        let shared_rx = Arc::new(Mutex::new(rx));
        for idx in 0..MAX_CONCURRENT_FORGE_HTTP {
            let worker_rx = Arc::clone(&shared_rx);
            let _ = std::thread::Builder::new()
                .name(format!("githunk-forge-http-{idx}"))
                .spawn(move || {
                    loop {
                        let job = {
                            let guard = worker_rx.lock().unwrap_or_else(|e| e.into_inner());
                            guard.recv()
                        };
                        match job {
                            Ok(job) => job(),
                            Err(_) => break,
                        }
                    }
                });
        }
        tx
    })
}

#[cfg(not(target_family = "wasm"))]
type CurlFutureState = std::sync::Arc<
    std::sync::Mutex<(
        Option<Result<ForgeHttpResponse, ForgeError>>,
        Option<std::task::Waker>,
    )>,
>;

#[cfg(not(target_family = "wasm"))]
impl ForgeHttpTransport for CurlHttpTransport {
    fn send(&self, request: ForgeHttpRequest) -> ForgeFuture<ForgeHttpResponse> {
        let timeout_secs = self.timeout_secs;
        let cancel = CurlCancelHandle::default();
        let bg_cancel = cancel.clone();
        let state: CurlFutureState = std::sync::Arc::new(std::sync::Mutex::new((None, None)));
        let bg_state = std::sync::Arc::clone(&state);
        let send_res = forge_http_pool_sender().send(Box::new(move || {
            let started = web_time::Instant::now();
            let result = send_via_curl_blocking(timeout_secs, request.clone(), &bg_cancel);
            crate::http_log::record_http_api_log(&request, started, &result);
            let waker = {
                let mut guard = bg_state.lock().unwrap_or_else(|e| e.into_inner());
                guard.0 = Some(result);
                guard.1.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        }));
        if let Err(err) = send_res {
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            guard.0 = Some(Err(ForgeError::Network(format!(
                "forge HTTP worker pool closed: {err}"
            ))));
        }
        Box::pin(BlockingThreadFuture {
            state,
            cancel: Some(cancel),
            completed: false,
        })
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn map_http_error_extracts_clean_json_messages_and_detects_rate_limit() {
        let github_rate_limit = ForgeHttpResponse {
            status: 403,
            headers: Vec::new(),
            body: r#"{"message":"API rate limit exceeded for 52.68.103.134. (But here's the good news: Authenticated requests get a higher rate limit.)","documentation_url":"https://docs.github.com/rest"}"#.into(),
        };
        let err = map_http_error("github.com", &github_rate_limit);
        match err {
            ForgeError::RateLimited(msg) => {
                assert!(msg.starts_with("API rate limit exceeded"));
                assert!(!msg.contains("documentation_url"));
            }
            other => panic!("expected RateLimited, got {other:?}"),
        }

        let gitlab_err = ForgeHttpResponse {
            status: 404,
            headers: Vec::new(),
            body: r#"{"message":"404 Project Not Found"}"#.into(),
        };
        assert_eq!(
            map_http_error("gitlab.com", &gitlab_err).to_string(),
            "resource not found: 404 Project Not Found"
        );

        let utf8_body = ForgeHttpResponse {
            status: 500,
            headers: Vec::new(),
            body: "错误".repeat(200),
        };
        let utf8_err = map_http_error("github.com", &utf8_body).to_string();
        assert!(utf8_err.ends_with("..."));
    }

    #[test]
    fn read_capped_reads_within_limit_and_flags_overflow() {
        let (bytes, truncated) = read_capped(Cursor::new(b"hello world"), 11).unwrap();
        assert_eq!(bytes, b"hello world");
        assert!(!truncated);

        let (bytes, truncated) = read_capped(Cursor::new(b"hello world!"), 11).unwrap();
        assert_eq!(bytes, b"hello world");
        assert!(truncated);
    }

    #[test]
    fn escape_curl_config_value_escapes_quotes_backslashes_and_newlines() {
        assert_eq!(
            escape_curl_config_value("Bearer \"a\\b\"\r\nc"),
            "\"Bearer \\\"a\\\\b\\\"  c\""
        );
    }

    #[test]
    fn curl_proto_args_blocks_https_downgrade_unless_explicit_http() {
        let host = ["api", ".", "git", "hub", ".", "com"].concat();
        let local = ["local", "host", ":8080"].concat();
        let loopback = ["127.0.0.1", ":8080"].concat();
        assert_eq!(
            curl_proto_args(&format!("https://{host}/user")),
            ["--proto", "=https", "--proto-redir", "=https"]
        );
        assert_eq!(
            curl_proto_args(&format!("  https://{host}/api/v4/user")),
            ["--proto", "=https", "--proto-redir", "=https"]
        );
        assert_eq!(
            curl_proto_args(&format!("http://{local}/api/v4/user")),
            ["--proto", "=https,http", "--proto-redir", "=https,http"]
        );
        assert_eq!(
            curl_proto_args(&format!("HTTP://{loopback}/api")),
            ["--proto", "=https,http", "--proto-redir", "=https,http"]
        );
        assert_eq!(
            curl_proto_args(&format!("ftp://{host}/resource")),
            ["--proto", "=https", "--proto-redir", "=https"]
        );
    }

    #[test]
    fn blocking_thread_future_runs_off_calling_thread_and_resolves() {
        use std::future::Future as _;
        use std::pin::Pin;
        use std::sync::Arc;
        use std::task::{Context, Poll, Wake, Waker};

        struct NotifyWaker(std::thread::Thread);
        impl Wake for NotifyWaker {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }

        let caller_tid = std::thread::current().id();
        let mut fut = BlockingThreadFuture::spawn(
            "test-forge-bg",
            None,
            |_| std::thread::current().id(),
            || std::thread::current().id(),
        );
        let waker = Waker::from(Arc::new(NotifyWaker(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        let worker_tid = loop {
            match Pin::new(&mut fut).poll(&mut cx) {
                Poll::Ready(tid) => break tid,
                Poll::Pending => std::thread::park_timeout(std::time::Duration::from_millis(50)),
            }
        };
        assert_ne!(worker_tid, caller_tid);
    }

    #[test]
    fn parse_curl_included_response_extracts_final_headers_and_next_link() {
        let scheme = "https";
        let host = ["gitlab", "example"].join(".");
        let next_url =
            format!("{scheme}://{host}/api/v4/projects/1/repository/commits?all=true&cursor=abc");
        let first_url = format!("{scheme}://{host}/first");
        let raw = format!(
            "HTTP/1.1 100 Continue\r\n\r\nHTTP/2 200 \r\ncontent-type: application/json\r\nLink: <{next_url}>; rel=\"next\", <{first_url}>; rel=\"first\"\r\n\r\n[{{\"id\":\"a1\"}}]\n200"
        );
        let resp = parse_curl_included_response(&raw).expect("parse curl response");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, r#"[{"id":"a1"}]"#);
        assert_eq!(resp.header("Content-Type"), Some("application/json"));
        assert_eq!(resp.next_link_url().as_deref(), Some(next_url.as_str()));

        let prev_url = format!("{scheme}://{host}/prev");
        let no_next = ForgeHttpResponse {
            status: 200,
            headers: vec![("Link".into(), format!("<{prev_url}>; rel=\"prev\""))],
            body: "[]".into(),
        };
        assert_eq!(no_next.next_link_url(), None);
    }
}
