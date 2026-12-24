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

#[test]
fn curl_request_rejects_nul_bytes_in_url_headers_or_body() {
    let base = || ForgeHttpRequest {
        method: HttpMethod::Get,
        url: "https://api.github.com/user".into(),
        headers: Vec::new(),
        body: None,
    };
    assert!(validate_curl_request_no_nul(&base()).is_ok());

    let mut bad_url = base();
    bad_url.url.push('\0');
    assert!(validate_curl_request_no_nul(&bad_url).is_err());

    let mut bad_header = base();
    bad_header.headers.push(("X-Test".into(), "val\0ue".into()));
    assert!(validate_curl_request_no_nul(&bad_header).is_err());

    let mut bad_body = base();
    bad_body.body = Some("ok\0bad".into());
    assert!(validate_curl_request_no_nul(&bad_body).is_err());
}
