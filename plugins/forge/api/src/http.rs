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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgeHttpResponse {
    pub status: u16,
    pub body: String,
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

/// Maps common HTTP error status codes returned by GitHub/GitLab APIs into
/// structured [`ForgeError`] variants.
pub fn map_http_error(host: &str, response: &ForgeHttpResponse) -> ForgeError {
    let detail = response.body.trim();
    let snippet = if detail.len() > 240 {
        format!("{}...", &detail[..240])
    } else {
        detail.to_owned()
    };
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

/// Maximum HTTP response payload accepted from `curl` (16 MiB).
#[cfg(not(target_family = "wasm"))]
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum stderr capture from `curl` (64 KiB).
#[cfg(not(target_family = "wasm"))]
const MAX_STDERR_BYTES: usize = 64 * 1024;

#[cfg(not(target_family = "wasm"))]
fn read_capped<R: std::io::Read>(
    reader: R,
    max_bytes: usize,
) -> std::io::Result<(Vec<u8>, bool)> {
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
    config.push_str("silent\nshow-error\n");
    config.push_str(&format!("max-time = {timeout_secs}\n"));
    config.push_str(&format!("max-filesize = {MAX_RESPONSE_BYTES}\n"));
    config.push_str(&format!("request = {}\n", request.method.as_str()));
    config.push_str(&format!("url = {}\n", escape_curl_config_value(&request.url)));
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

    let mut child = curl_command()
        .args([
            "--proto",
            "=https,http",
            "--proto-redir",
            "=https,http",
            "-K",
            "-",
            "-w",
            "\n%{http_code}",
        ])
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
    let (body, code_str) = raw.rsplit_once('\n').ok_or_else(|| {
        ForgeError::Protocol("curl output missing trailing HTTP status code".into())
    })?;
    let status = code_str.trim().parse::<u16>().map_err(|err| {
        ForgeError::Protocol(format!("invalid HTTP status code '{code_str}': {err}"))
    })?;

    Ok(ForgeHttpResponse {
        status,
        body: body.to_owned(),
    })
}

#[cfg(not(target_family = "wasm"))]
impl ForgeHttpTransport for CurlHttpTransport {
    fn send(&self, request: ForgeHttpRequest) -> ForgeFuture<ForgeHttpResponse> {
        let timeout_secs = self.timeout_secs;
        Box::pin(async move { send_via_curl_blocking(timeout_secs, request) })
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use std::io::Cursor;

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
}
