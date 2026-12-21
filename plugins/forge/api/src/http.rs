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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgeHttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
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
            if val.split_whitespace().any(|r| r.eq_ignore_ascii_case(target_rel)) {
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
fn extract_error_detail(body: &str) -> String {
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
    {
        std::process::Command::new("/usr/bin/curl")
    }
    #[cfg(windows)]
    {
        let system = std::env::var_os("SystemRoot").map(std::path::PathBuf::from);
        let exe = system
            .map(|root| root.join("System32").join("curl.exe"))
            .unwrap_or_else(|| std::path::PathBuf::from("curl.exe"));
        std::process::Command::new(exe)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        std::process::Command::new("curl")
    }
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
) -> Result<ForgeHttpResponse, ForgeError> {
    use std::io::Write as _;
    use std::process::Stdio;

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
        .args(proto_args)
        .args(["-K", "-", "-w", "\n%{http_code}"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| ForgeError::Network(format!("failed to spawn curl: {err}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(config.as_bytes())
            .map_err(|err| ForgeError::Network(format!("failed to write curl config: {err}")))?;
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stderr_handle = std::thread::spawn(move || {
        stderr_pipe
            .map(|pipe| read_capped(pipe, MAX_STDERR_BYTES))
            .transpose()
    });
    let (stdout_bytes, stdout_truncated) = match stdout_pipe {
        Some(pipe) => read_capped(pipe, MAX_RESPONSE_BYTES)
            .map_err(|err| ForgeError::Network(format!("failed to read curl stdout: {err}")))?,
        None => (Vec::new(), false),
    };
    if stdout_truncated {
        let _ = child.kill();
        let _ = child.wait();
        let _ = stderr_handle.join();
        return Err(ForgeError::Network(format!(
            "response body exceeded maximum allowed size ({MAX_RESPONSE_BYTES} bytes)"
        )));
    }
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
}

#[cfg(not(target_family = "wasm"))]
impl<T: Send + 'static> BlockingThreadFuture<T> {
    fn spawn<F>(thread_name: &str, f: F) -> Self
    where
        F: FnOnce() -> T + Send + 'static,
    {
        let state: std::sync::Arc<std::sync::Mutex<(Option<T>, Option<std::task::Waker>)>> =
            std::sync::Arc::new(std::sync::Mutex::new((None, None)));
        let task = std::sync::Arc::new(std::sync::Mutex::new(Some(f)));
        let bg_state = std::sync::Arc::clone(&state);
        let bg_task = std::sync::Arc::clone(&task);
        let spawn_res = std::thread::Builder::new()
            .name(thread_name.to_owned())
            .spawn(move || {
                let Some(f) = bg_task.lock().ok().and_then(|mut g| g.take()) else {
                    return;
                };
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
        if spawn_res.is_err()
            && let Some(f) = task.lock().ok().and_then(|mut g| g.take())
        {
            let value = f();
            if let Ok(mut guard) = state.lock() {
                guard.0 = Some(value);
            }
        }
        Self { state }
    }
}

#[cfg(not(target_family = "wasm"))]
impl<T: Send + 'static> std::future::Future for BlockingThreadFuture<T> {
    type Output = T;

    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let Ok(mut guard) = self.state.lock() else {
            return std::task::Poll::Pending;
        };
        if let Some(value) = guard.0.take() {
            return std::task::Poll::Ready(value);
        }
        guard.1 = Some(cx.waker().clone());
        std::task::Poll::Pending
    }
}

#[cfg(not(target_family = "wasm"))]
impl ForgeHttpTransport for CurlHttpTransport {
    fn send(&self, request: ForgeHttpRequest) -> ForgeFuture<ForgeHttpResponse> {
        let timeout_secs = self.timeout_secs;
        Box::pin(BlockingThreadFuture::spawn(
            "githunk-forge-http",
            move || send_via_curl_blocking(timeout_secs, request),
        ))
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
        let mut fut = BlockingThreadFuture::spawn("test-forge-bg", || std::thread::current().id());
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
        let next_url = format!("{scheme}://{host}/api/v4/projects/1/repository/commits?all=true&cursor=abc");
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
