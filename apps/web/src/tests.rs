use super::*;

#[test]
fn web_app_host_and_demo_services_wire_app_shell() {
    let host = WebAppHost;
    assert!(!host.capabilities().is_desktop);

    let (services, demo_path) = build_demo_services();
    assert_eq!(services.router.default_origin(), RepoOrigin::Demo);
    assert!(services.router.supports(&RepoOrigin::Demo));
    assert!(!services.router.supports(&RepoOrigin::Local));
    assert!(services.router.resolve(&RepoOrigin::Demo).is_some());
    assert!(services.router.resolve(&RepoOrigin::Local).is_none());
    assert!(!demo_path.as_os_str().is_empty());
}

#[test]
fn web_backend_router_tracks_connection_lifecycle() {
    let origin = RepoOrigin::RemoteWeb {
        endpoint: "wss://example.com/ws".to_owned(),
    };
    let router = WebBackendRouter::new(origin.clone(), OriginConnectionState::Connecting);
    assert_eq!(router.default_origin(), origin);
    assert!(router.resolve(&origin).is_none());
    assert_eq!(
        router.connection_state(&origin),
        OriginConnectionState::Connecting
    );

    let demo_bundle = Rc::new(DemoAsyncGitService::new()).into_bundle();
    router.set_connected(demo_bundle, "RPC v1".to_owned(), false);
    assert!(router.resolve(&origin).is_some());
    assert_eq!(
        router.connection_state(&origin),
        OriginConnectionState::Connected {
            server_version: "RPC v1".to_owned(),
            read_only: false,
        }
    );

    router.disconnect(&origin);
    assert!(router.resolve(&origin).is_none());
    assert_eq!(
        router.connection_state(&origin),
        OriginConnectionState::Disconnected
    );
}

#[test]
fn derives_ws_url_parses_and_strips_query_params() {
    let http_host = "example.com";
    assert_eq!(
        derive_ws_url("http:", http_host),
        format!("{}://{http_host}/ws", "ws")
    );
    assert_eq!(
        derive_ws_url("https:", http_host),
        format!("{}://{http_host}/ws", "wss")
    );
    assert_eq!(
        parse_query_param("?repo=%2Fhome%2Fdev%2Fgithunk&token=abc", "repo"),
        Some("/home/dev/githunk".to_owned())
    );
    assert_eq!(
        parse_query_param("?repo=/a&token=abc", "token"),
        Some("abc".to_owned())
    );
    assert_eq!(strip_query_param("?repo=/a&token=abc", "token"), "?repo=/a");
    assert_eq!(strip_query_param("?token=abc", "token"), "");
    assert_eq!(parse_query_param("?repo=", "repo"), None);
}

#[test]
fn open_url_allows_only_http_and_https_without_controls() {
    assert!(is_safe_external_url("https://github.com/org/repo"));
    assert!(is_safe_external_url("http://localhost:4173"));
    assert!(!is_safe_external_url("javascript:alert(1)"));
    assert!(!is_safe_external_url("data:text/html,<h1>x</h1>"));
    assert!(!is_safe_external_url("file:///etc/passwd"));
    assert!(!is_safe_external_url("https://example.com/\n"));
}

#[test]
fn export_mime_types_match_expected_extensions() {
    assert_eq!(
        mime_type_for_export_path(Path::new("review.md")),
        "text/markdown;charset=utf-8"
    );
    assert_eq!(
        mime_type_for_export_path(Path::new("REPORT.MARKDOWN")),
        "text/markdown;charset=utf-8"
    );
    assert_eq!(
        mime_type_for_export_path(Path::new("report.csv")),
        "text/csv;charset=utf-8"
    );
    assert_eq!(
        mime_type_for_export_path(Path::new("settings.json")),
        "application/json;charset=utf-8"
    );
    assert_eq!(
        mime_type_for_export_path(Path::new("notes.txt")),
        "text/plain;charset=utf-8"
    );
    assert_eq!(
        mime_type_for_export_path(Path::new("archive.bin")),
        "application/octet-stream"
    );
}

#[test]
fn demo_terminal_executor_runs_git_and_shell_commands() {
    let (services, demo_path) = build_demo_services();
    let exec = services
        .terminal
        .expect("demo terminal executor configured");

    fn poll_ready<T>(mut fut: BoxFuture<'_, T>) -> T {
        let waker = std::task::Waker::noop();
        let mut task_ctx = std::task::Context::from_waker(waker);
        match fut.as_mut().poll(&mut task_ctx) {
            std::task::Poll::Ready(val) => val,
            std::task::Poll::Pending => panic!("demo future should be immediately ready"),
        }
    }

    let status = poll_ready(exec.run_command(demo_path.clone(), "git status".to_owned())).unwrap();
    assert_eq!(status.exit_code, 0);
    assert!(status.stdout.contains("On branch"));

    let log = poll_ready(exec.run_command(demo_path.clone(), "git log".to_owned())).unwrap();
    assert_eq!(log.exit_code, 0);
    assert!(!log.stdout.trim().is_empty());

    let pwd = poll_ready(exec.run_command(demo_path.clone(), "pwd".to_owned())).unwrap();
    assert_eq!(pwd.exit_code, 0);
    assert!(
        pwd.stdout
            .contains(&demo_path.to_string_lossy().into_owned())
    );

    let unknown = poll_ready(exec.run_command(demo_path, "nonexistent_cmd".to_owned())).unwrap();
    assert_eq!(unknown.exit_code, 127);
    assert!(unknown.stderr.contains("not available"));
}

#[test]
fn resolves_language_preference_from_pathname_and_query() {
    assert_eq!(
        resolve_language_preference("/zh/playground/", ""),
        LanguagePreference::SimplifiedChinese
    );
    assert_eq!(
        resolve_language_preference("/zh/playground", ""),
        LanguagePreference::SimplifiedChinese
    );
    assert_eq!(
        resolve_language_preference("/zh-cn/playground/", ""),
        LanguagePreference::SimplifiedChinese
    );
    assert_eq!(
        resolve_language_preference("/playground/", ""),
        LanguagePreference::English
    );
    assert_eq!(
        resolve_language_preference("/en/playground/", ""),
        LanguagePreference::English
    );
    assert_eq!(
        resolve_language_preference("/playground/", "?lang=zh-CN"),
        LanguagePreference::SimplifiedChinese
    );
    assert_eq!(
        resolve_language_preference("/zh/playground/", "?lang=en"),
        LanguagePreference::English
    );
    assert_eq!(
        resolve_language_preference("/zh/playground/", "?lang=auto"),
        LanguagePreference::Auto
    );
    assert_eq!(
        resolve_language_preference("/", ""),
        LanguagePreference::Auto
    );
    assert_eq!(
        resolve_language_preference("/workspace", ""),
        LanguagePreference::Auto
    );
}

#[gpui_kit::test]
fn demo_submodule_navigation_reuses_same_tab_and_returns_without_stuck_loading(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        init_embedded_runtime(cx);
    });
    let (_, demo_path) = build_demo_services();
    let app_slot: std::rc::Rc<std::cell::RefCell<Option<gpui_kit::Entity<AppShell>>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let app_slot_init = std::rc::Rc::clone(&app_slot);
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(1200.0), gpui_kit::px(800.0)),
        move |window, cx| {
            let shell = create_demo_app_shell(window, cx);
            *app_slot_init.borrow_mut() = Some(shell.clone());
            gpui_kit::component::Root::new(shell, window, cx)
        },
    );
    let app = app_slot.borrow().clone().expect("app entity");
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();

    let sub_path = PathBuf::from(format!("{}/third_party/gpui-kit", demo_path.display()));
    let tab_id = app.read_with(&vcx, |app, cx| {
        assert_eq!(app.repository_tabs().count(), 1);
        let tab = app.active_tab().expect("active tab");
        let t = tab.read(cx);
        assert_eq!(t.active_worktree, demo_path);
        assert!(!t.shows_titlebar_progress());
        t.id
    });

    // Opening the submodule via `open_repository` (context menu path) must
    // reuse the existing tab instead of spawning a duplicate tab.
    app.update(&mut vcx, |app, cx| {
        app.open_repository(sub_path.clone(), cx);
    });
    vcx.run_until_parked();

    app.read_with(&vcx, |app, cx| {
        assert_eq!(
            app.repository_tabs().count(),
            1,
            "entering submodule must not create a second tab"
        );
        let tab = app.active_tab().expect("active tab");
        let t = tab.read(cx);
        assert_eq!(t.id, tab_id);
        assert_eq!(t.active_worktree, sub_path);
        assert_eq!(t.parent_stack, vec![demo_path.clone()]);
        assert!(!t.shows_titlebar_progress());
    });

    // Returning to the main module via breadcrumb `switch_view` must not stay stuck loading.
    app.update(&mut vcx, |app, cx| {
        app.switch_view(tab_id, demo_path.clone(), Vec::new(), cx);
    });
    vcx.run_until_parked();

    app.read_with(&vcx, |app, cx| {
        assert_eq!(app.repository_tabs().count(), 1);
        let tab = app.active_tab().expect("active tab");
        let t = tab.read(cx);
        assert_eq!(t.active_worktree, demo_path);
        assert!(t.parent_stack.is_empty());
        assert!(!t.loading, "main module must not remain in loading state");
        assert!(
            !t.is_working_tree_loading(),
            "main module must not remain in working_tree_loading state"
        );
        assert!(
            !t.is_local_refs_loading() && !t.is_remote_refs_loading(),
            "main module must not remain in refs loading state"
        );
        assert!(
            !t.shows_titlebar_progress(),
            "main module titlebar loading indicator must clear after returning from submodule"
        );
    });
}
