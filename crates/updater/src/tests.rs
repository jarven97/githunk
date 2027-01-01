use super::source::is_trusted_release_page_url;
use super::*;
use sha2::{Digest as _, Sha256};
use std::io::{Read as _, Write as _};
use std::net::{Shutdown, TcpListener};
use std::sync::mpsc;

fn asset(contents: &[u8]) -> Asset {
    Asset {
        url: String::new(),
        sha256: hex(&Sha256::digest(contents)),
        size: contents.len() as u64,
    }
}

#[test]
fn semver_precedence_and_validation() {
    let ordered = [
        "1.0.0-alpha",
        "1.0.0-alpha.1",
        "1.0.0-alpha.beta",
        "1.0.0-beta",
        "1.0.0-beta.2",
        "1.0.0-beta.11",
        "1.0.0-rc.1",
        "1.0.0",
    ];
    for pair in ordered.windows(2) {
        assert!(is_newer(pair[1], pair[0]), "{} <= {}", pair[0], pair[1]);
    }
    assert!(is_newer("v0.10.0", "0.9.0"));
    assert!(!is_newer("1.0.0+build.2", "1.0.0+build.1"));
    assert!(!is_newer("1.0.0", "1.0.0"));
    for invalid in [
        "latest",
        "1",
        "1.0",
        "01.0.0",
        "1.0.0-",
        "1.0.0-01",
        "1.0.0-a..b",
        "1.0.0+",
        "1.0.0-../../x",
        "1.0.0.1",
    ] {
        assert!(Version::parse(invalid).is_none(), "{invalid}");
    }
}

#[test]
fn release_selection_skips_drafts_and_missing_manifests() {
    let scheme = "https";
    let host = ["git", "hub", ".", "com"].concat();
    let base = format!("{scheme}://{host}/o/r/releases");
    let json = format!(
        r#"[
      {{"tag_name":"v9.0.0","html_url":"{base}/tag/v9.0.0","draft":true,"assets":[{{"name":"latest.json","browser_download_url":"{base}/download/v9.0.0/latest.json"}}]}},
      {{"tag_name":"v8.0.0","html_url":"{base}/tag/v8.0.0","assets":[]}},
      {{"tag_name":"v2.0.0-beta.2","html_url":"{base}/tag/v2.0.0-beta.2","assets":[{{"name":"latest.json","browser_download_url":"{base}/download/v2.0.0-beta.2/latest.json"}}]}},
      {{"tag_name":"v2.0.0-beta.11","html_url":"{base}/tag/v2.0.0-beta.11","assets":[{{"name":"latest.json","browser_download_url":"{base}/download/v2.0.0-beta.11/latest.json"}}]}}
    ]"#
    );
    let entries: Vec<ReleaseEntry> = serde_json::from_str(&json).unwrap();
    let source = newest_release(&entries).unwrap();
    assert_eq!(
        source.manifest_url,
        format!("{base}/download/v2.0.0-beta.11/latest.json")
    );
    assert_eq!(source.page_url, format!("{base}/tag/v2.0.0-beta.11"));
}

#[test]
fn release_selection_rejects_untrusted_page_urls() {
    let host = ["git", "hub", ".", "com"].concat();
    let other_host = ["exam", "ple", ".", "org"].concat();
    let base = format!("https://{host}/o/r/releases");
    assert!(is_trusted_release_page_url(&format!("{base}/tag/v1.0.0")));
    for bad in [
        format!("http://{host}/o/r/releases/tag/v1.0.0"),
        format!("https://{other_host}/o/r/releases/tag/v1.0.0"),
        format!("ftp://{host}/o/r"),
        "javascript:alert(1)".to_string(),
        format!("https://{host}/o/r/releases/tag/v1.0.0\nfoo"),
    ] {
        assert!(!is_trusted_release_page_url(&bad), "{bad}");
    }

    let untrusted = format!("https://{other_host}/untrusted");
    let json = format!(
        r#"[
      {{"tag_name":"v3.0.0","html_url":"{untrusted}","assets":[{{"name":"latest.json","browser_download_url":"{base}/download/v3.0.0/latest.json"}}]}},
      {{"tag_name":"v2.0.0","html_url":"{base}/tag/v2.0.0","assets":[{{"name":"latest.json","browser_download_url":"{base}/download/v2.0.0/latest.json"}}]}}
    ]"#
    );
    let entries: Vec<ReleaseEntry> = serde_json::from_str(&json).unwrap();
    let source = newest_release(&entries).unwrap();
    assert_eq!(source.page_url, format!("{base}/tag/v2.0.0"));
}

#[test]
fn atom_fallback_is_bounded_and_validated() {
    let feed = r#"<feed><link href="https://github.com/o/r/releases/tag/v1.0.0"/><link href="https://github.com/other/repo/releases/tag/v99.0.0"/><link href='https://github.com/o/r/releases/tag/v2.0.0'/></feed>"#;
    let tags = atom_tags(feed, "o/r");
    assert_eq!(tags, vec!["v2.0.0", "v1.0.0"]);
    let html = r#"<a href="/o/r/releases/download/v2.0.0/latest.json">latest.json</a>"#;
    assert_eq!(
        expanded_manifest_url(html, "v2.0.0").as_deref(),
        Some("https://github.com/o/r/releases/download/v2.0.0/latest.json")
    );
    assert!(expanded_manifest_url(html, "v1.0.0").is_none());
    assert!(
        expanded_manifest_url(
            r#"<a href="https://evil.example/o/r/releases/download/v2.0.0/latest.json">x</a>"#,
            "v2.0.0"
        )
        .is_none()
    );
}

#[test]
fn atom_fallback_searches_older_releases_and_is_bounded() {
    let tags = vec![
        "v3.0.0".to_string(),
        "v2.0.0".to_string(),
        "v1.0.0".to_string(),
    ];
    let mut requested = Vec::new();
    let source = atom_source("o/r", &tags, |tag| {
        requested.push(tag.to_string());
        if tag == "v3.0.0" {
            Ok("<html>no manifest</html>".to_string())
        } else {
            Ok(format!(
                r#"<a href="/o/r/releases/download/{tag}/latest.json">latest.json</a>"#
            ))
        }
    })
    .unwrap();
    assert_eq!(requested, vec!["v3.0.0", "v2.0.0"]);
    assert_eq!(
        source.manifest_url,
        "https://github.com/o/r/releases/download/v2.0.0/latest.json"
    );
    assert_eq!(
        source.page_url,
        "https://github.com/o/r/releases/tag/v2.0.0"
    );

    let tags: Vec<_> = (1..=MAX_ATOM_RELEASES + 5)
        .map(|number| format!("v{number}.0.0"))
        .collect();
    let mut requests = 0;
    let error = atom_source("o/r", &tags, |_| {
        requests += 1;
        Ok(String::new())
    })
    .unwrap_err();
    assert_eq!(requests, MAX_ATOM_RELEASES);
    assert!(
        error
            .to_string()
            .contains(&format!("newest {MAX_ATOM_RELEASES}"))
    );
}

#[test]
fn repository_is_explicit() {
    assert_eq!(parse_repo("owner/repo"), Some("owner/repo".into()));
    assert_eq!(
        parse_repo("https://github.com/owner/repo.git/"),
        Some("owner/repo".into())
    );
    assert_eq!(parse_repo("OWNER/repo"), Some("OWNER/repo".into()));
    for invalid in [
        "",
        "own er/repo",
        "https://gitlab.com/o/r",
        "https://github.com/o/r/issues",
        "repo",
        "../repo",
    ] {
        assert!(parse_repo(invalid).is_none(), "{invalid}");
    }
}

#[test]
fn manifest_selects_only_verified_assets() {
    let sha = "AB".repeat(32);
    let manifest = parse_manifest(&format!(
        r#"{{"version":"v1.2.3","notes":"notes","assets":{{
      "test-key":{{"url":"https://example.com/a.dmg","sha256":"{sha}","size":12}},
      "bad-size":{{"url":"https://example.com/b","sha256":"{sha}","size":0}},
      "bad-sha":{{"url":"https://example.com/c","sha256":"no","size":1}},
      "bad-url":{{"url":"file:///etc/passwd","sha256":"{sha}","size":1}}
    }}}}"#
    ))
    .unwrap();
    assert_eq!(select_asset(&manifest, "test-key").unwrap().size, 12);
    assert!(select_asset(&manifest, "bad-size").is_none());
    assert!(select_asset(&manifest, "bad-sha").is_none());
    assert!(select_asset(&manifest, "bad-url").is_none());
    assert!(select_asset(&manifest, "missing").is_none());
    let ws_manifest = parse_manifest(&format!(
        r#"{{"version":"v1.2.3","assets":{{"ws":{{"url":"https://example.com/a b.dmg","sha256":"{sha}","size":1}},"ctrl":{{"url":"https://example.com/a\nb.dmg","sha256":"{sha}","size":1}}}}}}"#
    ))
    .unwrap();
    assert!(select_asset(&ws_manifest, "ws").is_none());
    assert!(select_asset(&ws_manifest, "ctrl").is_none());
    let release = evaluate(manifest, "1.2.2", "test-key").unwrap();
    assert_eq!(release.version(), "1.2.3");
    assert_eq!(release.notes(), "notes");
    assert!(!release.is_prerelease());
    assert!(parse_manifest("<html>").is_err());
    assert!(parse_manifest(r#"{"version":"latest"}"#).is_err());
}

#[test]
fn prerelease_confirmation_is_only_stable_to_prerelease() {
    let release = |version: &str| {
        evaluate(
            parse_manifest(&format!(r#"{{"version":"{version}"}}"#)).unwrap(),
            "0.0.0",
            "x",
        )
        .unwrap()
    };
    assert!(release("1.0.0-beta.1").needs_prerelease_confirmation());
    assert!(!release("1.0.0").needs_prerelease_confirmation());
    assert!(needs_confirmation("1.0.0", "2.0.0-beta.1"));
    assert!(!needs_confirmation("1.0.0-beta.1", "2.0.0-beta.2"));
    assert!(!needs_confirmation("1.0.0", "2.0.0"));
}

#[test]
fn curl_redirects_cannot_downgrade_release_builds() {
    assert_eq!(
        curl_protocol_options(true),
        ["--proto", "=http,https", "--proto-redir", "=http,https"]
    );
    assert_eq!(
        curl_protocol_options(false),
        ["--proto", "=https", "--proto-redir", "=https"]
    );
}

#[test]
fn check_interval_handles_clock_changes() {
    assert!(due(None, 10));
    assert!(!due(Some(10), 10 + CHECK_INTERVAL_SECS - 1));
    assert!(due(Some(10), 10 + CHECK_INTERVAL_SECS));
    assert!(due(Some(100), 10));
}

#[test]
fn check_timestamp_round_trips() {
    let directory = work_dir("test").unwrap();
    let path = directory.join(CHECK_FILE);
    assert_eq!(load_check(&path), None);
    save_check(&path, 1234);
    assert_eq!(load_check(&path), Some(1234));
    save_check(&path, 5678);
    assert_eq!(load_check(&path), Some(5678));
    fs::remove_dir_all(directory).unwrap();
}

fn serve_once(response: &'static [u8]) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/update.dmg", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut request = Vec::new();
        let mut buf = [0u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => request.extend_from_slice(&buf[..n]),
            }
        }
        stream.write_all(response).unwrap();
        let _ = stream.flush();
        let _ = stream.shutdown(Shutdown::Write);
        let _ = stream.read(&mut buf);
    });
    (url, server)
}

#[test]
fn downloads_verify_and_publish_only_complete_bytes() {
    let contents = b"verified package";
    let response =
        b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\nverified package";
    let (url, server) = serve_once(response);
    let directory = work_dir("download").unwrap();
    let staging = directory.join("package.dmg.part");
    let target = directory.join("package.dmg");
    let mut asset = asset(contents);
    asset.url = url;
    let progress = AtomicU64::new(0);
    download(&asset, &staging, &progress, &CancelToken::default()).unwrap();
    assert_eq!(
        progress.load(AtomicOrdering::Relaxed),
        contents.len() as u64
    );
    fs::rename(&staging, &target).unwrap();
    assert!(verify_file(&target, asset.size, &asset.sha256).is_ok());
    server.join().unwrap();
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn truncated_and_mismatched_packages_are_removed() {
    let response = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nabc";
    let (url, server) = serve_once(response);
    let directory = work_dir("truncated").unwrap();
    let staging = directory.join("package.dmg");
    let mut asset = asset(b"abc");
    asset.url = url;
    assert!(
        download(
            &asset,
            &staging,
            &AtomicU64::new(0),
            &CancelToken::default()
        )
        .is_err()
    );
    assert!(!staging.exists());
    server.join().unwrap();
    assert!(verify_values(3, &asset.sha256, 4, &asset.sha256).is_err());
    assert!(verify_values(3, &"0".repeat(64), 3, &asset.sha256).is_err());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn cancellation_interrupts_a_blocked_download() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/slow", listener.local_addr().unwrap());
    let (started_tx, started_rx) = mpsc::channel();
    let (stop_tx, stop_rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nabc")
            .unwrap();
        started_tx.send(()).unwrap();
        let _ = stop_rx.recv_timeout(Duration::from_secs(10));
    });
    let directory = work_dir("cancel").unwrap();
    let staging = directory.join("package.dmg");
    let mut asset = asset(b"abc");
    asset.url = url;
    // Must be >= the server's Content-Length (100) so curl blocks waiting for
    // the remaining bytes instead of failing immediately with --max-filesize.
    asset.size = 100;
    let cancel = CancelToken::default();
    let worker_cancel = cancel.clone();
    let worker_staging = staging.clone();
    let worker = std::thread::spawn(move || {
        download(&asset, &worker_staging, &AtomicU64::new(0), &worker_cancel)
    });
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    cancel.cancel();
    let error = worker.join().unwrap().unwrap_err();
    assert!(
        error.is::<Cancelled>(),
        "expected Cancelled, got: {error:#}"
    );
    assert!(!staging.exists());
    let _ = stop_tx.send(());
    let _ = server.join();
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn cancellation_interrupts_before_first_byte() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/hang", listener.local_addr().unwrap());
    let (started_tx, started_rx) = mpsc::channel();
    let (stop_tx, stop_rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (_stream, _) = listener.accept().unwrap();
        started_tx.send(()).unwrap();
        let _ = stop_rx.recv_timeout(Duration::from_secs(10));
    });
    let directory = work_dir("cancel-before-byte").unwrap();
    let staging = directory.join("package.dmg");
    let mut asset = asset(b"abc");
    asset.url = url;
    let cancel = CancelToken::default();
    let worker_cancel = cancel.clone();
    let worker_staging = staging.clone();
    let worker = std::thread::spawn(move || {
        download(&asset, &worker_staging, &AtomicU64::new(0), &worker_cancel)
    });
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let start = std::time::Instant::now();
    cancel.cancel();
    let error = worker.join().unwrap().unwrap_err();
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "cancellation took {:?}",
        start.elapsed()
    );
    assert!(error.is::<Cancelled>());
    assert!(!staging.exists());
    let _ = stop_tx.send(());
    let _ = server.join();
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn safe_names_and_staging_paths() {
    assert_eq!(
        url_file_name("https://x/a/GitHunk.dmg?token=x"),
        "GitHunk.dmg"
    );
    for invalid in ["https://x/", "https://x/..", "https://x/%2e%2e"] {
        assert_eq!(url_file_name(invalid), "update-package");
    }
    let target = Path::new("/tmp/GitHunk.dmg");
    assert_ne!(unique_staging(target), unique_staging(target));
    assert_eq!(
        with_suffix(target, ".part"),
        PathBuf::from("/tmp/GitHunk.dmg.part")
    );
}

#[test]
fn elevated_installer_revalidates_a_protected_copy() {
    let sha = "AB".repeat(32);
    let setup = Path::new("C:\\Users\\O'Brien\\setup.exe");
    let exe = Path::new("C:\\Program Files\\GitHunk\\GitHunk.exe");
    let elevated = elevated_installer_script(setup, 123, &sha);
    assert!(elevated.contains("[IO.FileShare]::Read"));
    assert!(elevated.contains("$total -ne 123 -or $actual -ne 'ab"));
    assert!(elevated.contains("SetAccessRuleProtection($true,$false)"));
    assert!(elevated.contains("Start-Process -FilePath $verifiedSetup -ArgumentList '/S'"));
    assert!(!elevated.contains("-Verb RunAs"));
    assert!(!elevated.contains("-Verb Runas"));
    assert!(elevated.contains("'C:\\Users\\O''Brien\\setup.exe'"));
    assert!(!elevated.contains("Start-Process -FilePath 'C:\\Users\\O''Brien\\setup.exe'"));
    assert!(!elevated.contains("GitHunk.exe"));

    let outer = installer_script(setup, exe, 42, 123, &sha);
    let expected_encoded = encode_powershell_utf16le_base64(&elevated);
    assert!(outer.contains("-Verb RunAs"));
    assert!(outer.contains("-EncodedCommand"));
    assert!(outer.contains(&expected_encoded));
    assert!(!outer.contains("Set-Acl"));
    assert!(!outer.contains("GitHunk-update-"));
    assert!(outer.contains("Start-Process -FilePath 'C:\\Program Files\\GitHunk\\GitHunk.exe'"));

    // Verbatim `\\?\` paths from fs::canonicalize must be stripped before PowerShell 5.1 sees them.
    let verbatim_setup = Path::new(r"\\?\C:\Users\O'Brien\setup.exe");
    let verbatim_exe = Path::new(r"\\?\C:\Program Files\GitHunk\GitHunk.exe");
    let elevated_v = elevated_installer_script(verbatim_setup, 123, &sha);
    assert!(!elevated_v.contains(r"\\?\"));
    assert!(elevated_v.contains("'C:\\Users\\O''Brien\\setup.exe'"));
    let outer_v = installer_script(verbatim_setup, verbatim_exe, 42, 123, &sha);
    assert!(!outer_v.contains(r"\\?\"));
    assert!(outer_v.contains("Start-Process -FilePath 'C:\\Program Files\\GitHunk\\GitHunk.exe'"));
}

#[test]
fn helper_arguments_are_strict() {
    let sha = "ab".repeat(32);
    let setup = PathBuf::from("setup.exe");
    let exe = PathBuf::from("app.exe");
    assert_eq!(installer_args(["app"]), InstallerArgs::Normal);
    assert_eq!(
        installer_args(["app", "--other", "x"]),
        InstallerArgs::Normal
    );
    assert_eq!(
        installer_args([
            "app",
            UPDATE_INSTALL_ARG,
            "setup.exe",
            "app.exe",
            "42",
            sha.as_str(),
            "3"
        ]),
        InstallerArgs::Install {
            setup,
            exe,
            pid: 42,
            sha256: sha.clone(),
            size: 3
        }
    );
    assert_eq!(
        installer_args([
            "app",
            UPDATE_INSTALL_ARG,
            "setup.exe",
            "app.exe",
            "0",
            "bad",
            "3"
        ]),
        InstallerArgs::Invalid
    );
    assert_eq!(
        installer_args(["app", UPDATE_INSTALL_ARG]),
        InstallerArgs::Invalid
    );
    for size in ["0", &(MAX_PACKAGE_BYTES + 1).to_string()] {
        assert_eq!(
            installer_args([
                "app",
                UPDATE_INSTALL_ARG,
                "setup.exe",
                "app.exe",
                "42",
                sha.as_str(),
                size
            ]),
            InstallerArgs::Invalid
        );
    }
}
