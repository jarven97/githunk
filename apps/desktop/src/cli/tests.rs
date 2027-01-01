use super::*;
use githunk_plugin_git_cli::GIT_CLI_COMMANDS;

#[test]
fn parse_cli_args_handles_version_help_flags_and_relative_paths() {
    let cwd = std::env::temp_dir();
    assert_eq!(
        parse_cli_args(["--version"], &cwd, true, GIT_CLI_COMMANDS),
        CliAction::PrintVersion
    );
    assert_eq!(
        parse_cli_args(["-V"], &cwd, false, GIT_CLI_COMMANDS),
        CliAction::PrintVersion
    );
    assert_eq!(
        parse_cli_args(["--help"], &cwd, true, GIT_CLI_COMMANDS),
        CliAction::PrintHelp
    );
    assert_eq!(
        parse_cli_args(["-h"], &cwd, false, GIT_CLI_COMMANDS),
        CliAction::PrintHelp
    );

    assert_eq!(
        parse_cli_args(["-psn_0_12345", "."], &cwd, true, GIT_CLI_COMMANDS),
        CliAction::Launch {
            paths: vec![
                githunk_util::path::canonicalize_path(&cwd).unwrap_or_else(|_| cwd.clone())
            ],
            detach: true,
            foreground: false,
            silent: false,
        }
    );

    assert_eq!(
        parse_cli_args(["--wait", "."], &cwd, true, GIT_CLI_COMMANDS),
        CliAction::Launch {
            paths: vec![
                githunk_util::path::canonicalize_path(&cwd).unwrap_or_else(|_| cwd.clone())
            ],
            detach: false,
            foreground: true,
            silent: false,
        }
    );

    assert_eq!(
        parse_cli_args(
            ["--detach", "--", "-weird-repo"],
            &cwd,
            false,
            GIT_CLI_COMMANDS
        ),
        CliAction::Launch {
            paths: vec![cwd.join("-weird-repo")],
            detach: true,
            foreground: false,
            silent: false,
        }
    );
}

#[test]
fn parse_cli_args_dispatches_subcommands_aliases_help_and_path_disambiguation() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system time")
        .as_nanos();
    let cwd = std::env::temp_dir().join(format!(
        "githunk-cli-parse-test-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&cwd).expect("create temp cwd");

    // Canonical subcommand
    assert_eq!(
        parse_cli_args(["show", "HEAD"], &cwd, true, GIT_CLI_COMMANDS),
        CliAction::RunCommand {
            invocation: CliInvocation {
                command: "show".into(),
                args: vec!["HEAD".into()],
                cwd: cwd.clone(),
            },
            detach: true,
            foreground: false,
        }
    );

    // Alias resolves to canonical command name
    assert_eq!(
        parse_cli_args(["workspace", "work"], &cwd, false, GIT_CLI_COMMANDS),
        CliAction::RunCommand {
            invocation: CliInvocation {
                command: "ws".into(),
                args: vec!["work".into()],
                cwd: cwd.clone(),
            },
            detach: false,
            foreground: false,
        }
    );

    // Per-command --help
    assert_eq!(
        parse_cli_args(["blame", "--help"], &cwd, true, GIT_CLI_COMMANDS),
        CliAction::PrintCommandHelp(GIT_CLI_COMMANDS[1])
    );

    // `--` forces path interpretation even if name matches a subcommand
    assert_eq!(
        parse_cli_args(["--", "show"], &cwd, false, GIT_CLI_COMMANDS),
        CliAction::Launch {
            paths: vec![cwd.join("show")],
            detach: false,
            foreground: false,
            silent: false,
        }
    );

    // Existing directory named `show` in cwd is treated as a path, not a subcommand
    let show_dir = cwd.join("show");
    std::fs::create_dir_all(&show_dir).expect("create show dir");
    assert_eq!(
        parse_cli_args(["show"], &cwd, false, GIT_CLI_COMMANDS),
        CliAction::Launch {
            paths: vec![githunk_util::path::canonicalize_path(&show_dir).unwrap_or(show_dir)],
            detach: false,
            foreground: false,
            silent: false,
        }
    );

    let _ = std::fs::remove_dir_all(&cwd);
}

#[test]
fn help_text_includes_plugin_commands_and_command_help_renders_examples() {
    let top = help_text(GIT_CLI_COMMANDS);
    assert!(top.contains("COMMANDS:"));
    assert!(top.contains("show"));
    assert!(top.contains("blame"));
    assert!(top.contains("log"));
    assert!(top.contains("ws"));

    let blame_help = command_help_text(&GIT_CLI_COMMANDS[1]);
    assert!(blame_help.contains("githunk blame <file[:line]>"));
    assert!(blame_help.contains("annotate"));
    assert!(blame_help.contains("EXAMPLES:"));
}

#[cfg(unix)]
#[test]
fn unix_ipc_server_receives_forwarded_paths_and_synchronous_command_replies() {
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc;

    // 1. Path forwarding with token check & JSON IpcResponse
    let (mut client, mut server) = UnixStream::pair().expect("create unix socketpair");
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        handle_ipc_connection(&mut server, Some("secret"), &|req| {
            let _ = tx.send(req);
            IpcResponse::ok()
        });
    });
    let request = IpcRequest {
        token: "secret".to_owned(),
        paths: vec![PathBuf::from("/tmp/example-repo")],
        invocation: None,
        activate: true,
    };
    assert_eq!(
        send_ipc_request_on(&mut client, &request),
        Some(IpcResponse::ok())
    );
    handle.join().expect("join ipc server thread");
    let received = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("receive IPC request");
    assert_eq!(received, request);

    // 2. Plugin CLI command round-trip returning stdout and non-zero error exit code
    let (mut cmd_client, mut cmd_server) = UnixStream::pair().expect("create unix socketpair");
    let cmd_handle = std::thread::spawn(move || {
        handle_ipc_connection(&mut cmd_server, None, &|req| {
            let inv = req.invocation.expect("expected invocation");
            assert_eq!(inv.command, "ws");
            IpcResponse::from_outcome(&CliOutcome::ok_with_stdout("Work\t(2 repos)\n"))
        });
    });
    let cmd_request = IpcRequest {
        token: String::new(),
        paths: Vec::new(),
        invocation: Some(CliInvocation {
            command: "ws".into(),
            args: Vec::new(),
            cwd: PathBuf::from("/tmp"),
        }),
        activate: true,
    };
    let resp = send_ipc_request_on(&mut cmd_client, &cmd_request).expect("receive reply");
    cmd_handle.join().expect("join command ipc thread");
    assert!(resp.ok);
    assert_eq!(resp.exit_code, 0);
    assert_eq!(resp.stdout.as_deref(), Some("Work\t(2 repos)\n"));

    // 3. Error outcome propagates exit_code and stderr
    let (mut err_client, mut err_server) = UnixStream::pair().expect("create unix socketpair");
    let err_handle = std::thread::spawn(move || {
        handle_ipc_connection(&mut err_server, None, &|_| {
            IpcResponse::from_outcome(&CliOutcome::error("workspace not found: ghost"))
        });
    });
    let err_resp = send_ipc_request_on(&mut err_client, &cmd_request).expect("receive error");
    err_handle.join().expect("join error ipc thread");
    assert!(!err_resp.ok);
    assert_eq!(err_resp.exit_code, 1);
    assert_eq!(
        err_resp.stderr.as_deref(),
        Some("workspace not found: ghost")
    );

    // 5. When the host environment permits AF_UNIX bind, exercise full socket lifecycle
    let socket_dir = PathBuf::from(format!(
        "/tmp/gh-ipc-t-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos()
    ));
    let socket_path = socket_dir.join("ipc.sock");
    let (tx2, rx2) = mpsc::channel();
    if let Some(guard) = start_unix_ipc_server(socket_path.clone(), move |req| {
        let _ = tx2.send(req);
        IpcResponse::ok()
    }) {
        let can_connect = match UnixStream::connect(&socket_path) {
            Ok(_) => true,
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => false,
            Err(_) => true,
        };
        if can_connect {
            assert_eq!(
                try_forward_to_unix_socket(&socket_path, &[PathBuf::from("/tmp/example-repo")]),
                Some(IpcResponse::ok())
            );
            let received = rx2
                .recv_timeout(Duration::from_secs(2))
                .expect("receive IPC request from unix socket");
            assert!(received.activate);
            assert_eq!(received.paths, vec![PathBuf::from("/tmp/example-repo")]);
        }
        drop(guard);
        assert!(!socket_path.exists());
    }
    let _ = std::fs::remove_dir_all(&socket_dir);

    // 6. Oversized IPC frames exceeding MAX_IPC_MESSAGE_BYTES must be rejected.
    let (mut big_client, mut big_server) = UnixStream::pair().expect("create unix socketpair");
    let (tx3, rx3) = mpsc::channel();
    let big_handle = std::thread::spawn(move || {
        handle_ipc_connection(&mut big_server, None, &|req| {
            let _ = tx3.send(req);
            IpcResponse::ok()
        });
    });
    let huge = format!("{}\n", "a".repeat((MAX_IPC_MESSAGE_BYTES as usize) + 64));
    let _ = big_client.write_all(huge.as_bytes());
    let _ = big_client.flush();
    drop(big_client);
    big_handle.join().expect("join oversized ipc thread");
    assert!(rx3.try_recv().is_err());
}

#[cfg(unix)]
#[test]
fn unix_cli_install_and_uninstall_round_trip() {
    let base =
        std::env::temp_dir().join(format!("githunk-cli-install-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let target = base.join("githunk");
    let fallback = base.join("fallback-bin/githunk");
    let fake_exe = base.join("GitHunk.app/Contents/MacOS/githunk");
    std::fs::create_dir_all(fake_exe.parent().unwrap()).unwrap();
    std::fs::write(&fake_exe, b"").unwrap();

    assert_eq!(
        cli_install_status_at(&target),
        CliInstallStatus::NotInstalled {
            target: target.clone()
        }
    );

    let installed =
        install_cli_at_with_fallback(&fake_exe, &target, &fallback).expect("install symlink");
    assert_eq!(installed, target);
    assert!(fallback.is_file());
    assert!(
        !base
            .join("GitHunk.app/Contents/Resources/bin/githunk")
            .exists()
    );
    assert_eq!(
        cli_install_status_at(&target),
        CliInstallStatus::Installed {
            target: target.clone()
        }
    );

    let script = build_unix_wrapper_script(&fake_exe);
    assert!(script.contains("export GITHUNK_CLI=1"));
    assert!(script.contains("exec '"));

    uninstall_cli_at(&target).expect("uninstall symlink");
    assert_eq!(
        cli_install_status_at(&target),
        CliInstallStatus::NotInstalled {
            target: target.clone()
        }
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn default_unix_cli_target_respects_platform_and_home() {
    let home = PathBuf::from("/home/tester");
    #[cfg(target_os = "linux")]
    assert_eq!(
        default_unix_cli_target_with_home(Some(home.as_path())),
        PathBuf::from("/home/tester/.local/bin/githunk")
    );
    #[cfg(not(target_os = "linux"))]
    assert_eq!(
        default_unix_cli_target_with_home(Some(home.as_path())),
        PathBuf::from("/usr/local/bin/githunk")
    );

    assert_eq!(
        default_unix_cli_target_with_home(None),
        PathBuf::from("/usr/local/bin/githunk")
    );
}

#[test]
fn parse_silent_flag() {
    let cwd = Path::new("/tmp");
    assert_eq!(
        parse_cli_args(["--silent"], cwd, false, GIT_CLI_COMMANDS),
        CliAction::Launch {
            paths: Vec::new(),
            detach: false,
            foreground: false,
            silent: true,
        }
    );
    assert_eq!(
        parse_cli_args(["--minimized"], cwd, false, GIT_CLI_COMMANDS),
        CliAction::Launch {
            paths: Vec::new(),
            detach: false,
            foreground: false,
            silent: true,
        }
    );
}
