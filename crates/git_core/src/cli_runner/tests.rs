use super::*;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "githunk-cli-{label}-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn restricted_git_cli_disables_hooks_and_preserves_host_transport_auth() {
    let mut vars = HashMap::new();
    vars.insert(
        "GIT_SSH_COMMAND".to_owned(),
        "ssh -i /tmp/id_ed25519".to_owned(),
    );
    vars.insert("GIT_EXTERNAL_DIFF".to_owned(), "/tmp/evil-diff".to_owned());
    let env = ShellEnvironment(Arc::new(vars));
    let cli = GitCli::with_environment(env).with_restricted(true);
    assert!(cli.is_restricted());
    let command = cli.command(Path::new("/"), &["status"]);
    let args: Vec<String> = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(args.iter().any(|arg| arg == "protocol.ext.allow=never"));
    assert!(args.iter().any(|arg| arg == "core.fsmonitor=false"));
    assert!(args.iter().any(|arg| arg == "diff.external=false"));
    assert!(args.iter().any(|arg| arg.starts_with("core.hooksPath=")));
    assert!(!args.iter().any(|arg| arg == "core.sshCommand=false"));
    assert!(!args.iter().any(|arg| arg == "credential.helper="));

    let env_val = |name: &str| {
        command
            .get_envs()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
    };
    assert_eq!(
        env_val("GIT_SSH_COMMAND").as_deref(),
        Some("ssh -i /tmp/id_ed25519")
    );
    assert_eq!(env_val("GIT_EXTERNAL_DIFF"), None);

    let default_cli = GitCli::default();
    assert!(!default_cli.is_restricted());
    let default_args: Vec<String> = default_cli
        .command(Path::new("/"), &["status"])
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(!default_args.iter().any(|arg| arg == "core.fsmonitor=false"));
}

#[test]
fn git_commands_are_non_interactive() {
    let cli = GitCli::default();
    let command = cli.command(Path::new("/"), &["pull", "--ff", "--progress"]);

    let env = |name: &str| {
        command
            .get_envs()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
    };

    assert_eq!(env("GIT_TERMINAL_PROMPT").as_deref(), Some("0"));
    assert_eq!(env("GIT_MERGE_AUTOEDIT").as_deref(), Some("no"));
    assert_eq!(env("GIT_ASKPASS"), None);
    assert_eq!(env("SSH_ASKPASS"), None);
    // Foreground operations (Pull included) mirror GitComet: no
    // `GCM_INTERACTIVE=Never` and no `credential.interactive=false`.
    // Those belong to GitComet's background-git branch only.
    assert_eq!(env("GCM_INTERACTIVE"), None);

    let args: Vec<String> = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(!args.iter().any(|arg| arg == "credential.interactive=false"));
}

#[test]
fn reports_spawn_errors_for_missing_working_directories() {
    let root = temp_dir("missing");
    let cli = GitCli::default();
    let error = cli
        .run(&root.join("does-not-exist"), &["status"])
        .unwrap_err();
    assert!(matches!(error, CliError::Spawn { .. }));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn checked_and_unchecked_commands_preserve_git_failures() {
    let root = temp_dir("failure");
    let cli = GitCli::default();
    cli.run(&root, &["init", "-q"]).unwrap();

    let output = cli
        .output_unchecked(&root, &["rev-parse", "--verify", "missing-ref"], None)
        .unwrap();
    assert!(!output.status.success());
    assert!(!output.stderr.is_empty());

    let error = cli
        .output(&root, &["rev-parse", "--verify", "missing-ref"], None)
        .unwrap_err();
    match error {
        CliError::Failed { stderr, .. } => assert!(!stderr.is_empty()),
        other => panic!("expected CliError::Failed, got {other:?}"),
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn streams_large_stdin_without_deadlocking() {
    let root = temp_dir("stdin");
    let cli = GitCli::default();
    cli.run(&root, &["init", "-q"]).unwrap();
    let content = vec![b'x'; 1024 * 1024];
    let streamed = cli
        .output(&root, &["hash-object", "--stdin"], Some(&content))
        .unwrap();
    std::fs::write(root.join("input.bin"), &content).unwrap();
    let file = cli
        .output(&root, &["hash-object", "input.bin"], None)
        .unwrap();
    assert_eq!(streamed.stdout, file.stdout);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn applies_shell_environment_overrides() {
    let root = temp_dir("environment");
    let cli = GitCli::default();
    cli.run(&root, &["init", "-q"]).unwrap();
    let environment = ShellEnvironment(Arc::new(HashMap::from([
        ("GIT_CONFIG_COUNT".into(), "1".into()),
        ("GIT_CONFIG_KEY_0".into(), "user.name".into()),
        ("GIT_CONFIG_VALUE_0".into(), "Environment User".into()),
    ])));
    let output = GitCli::with_environment(environment)
        .output(&root, &["config", "--get", "user.name"], None)
        .unwrap();
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "Environment User"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn repository_environment_cannot_redirect_writes_to_another_repository() {
    let root = temp_dir("repository-environment");
    let target = root.join("target");
    let other = root.join("other");
    std::fs::create_dir(&target).unwrap();
    std::fs::create_dir(&other).unwrap();
    let cli = GitCli::default();
    for dir in [&target, &other] {
        cli.run(dir, &["init", "-q"]).unwrap();
    }
    let environment = ShellEnvironment(Arc::new(HashMap::from([
        (
            "GIT_DIR".into(),
            other.join(".git").to_string_lossy().into_owned(),
        ),
        ("GIT_WORK_TREE".into(), other.to_string_lossy().into_owned()),
        (
            "GIT_COMMON_DIR".into(),
            other.join(".git").to_string_lossy().into_owned(),
        ),
        (
            "GIT_INDEX_FILE".into(),
            other.join(".git/index").to_string_lossy().into_owned(),
        ),
        (
            "GIT_OBJECT_DIRECTORY".into(),
            other.join(".git/objects").to_string_lossy().into_owned(),
        ),
        (
            "GIT_ALTERNATE_OBJECT_DIRECTORIES".into(),
            other.join(".git/objects").to_string_lossy().into_owned(),
        ),
        ("GIT_NAMESPACE".into(), "redirected".into()),
        (
            "git_dir".into(),
            other.join(".git").to_string_lossy().into_owned(),
        ),
        ("GIT_CONFIG_COUNT".into(), "1".into()),
        ("GIT_CONFIG_KEY_0".into(), "user.name".into()),
        ("GIT_CONFIG_VALUE_0".into(), "Environment User".into()),
    ])));
    let cli = GitCli::with_environment(environment);
    std::fs::write(target.join("target.txt"), "target\n").unwrap();
    cli.run(&target, &["add", "target.txt"]).unwrap();

    let target_files = cli.output(&target, &["ls-files", "-z"], None).unwrap();
    assert_eq!(target_files.stdout, b"target.txt\0");
    let other_files = cli.output(&other, &["ls-files", "-z"], None).unwrap();
    assert!(other_files.stdout.is_empty());
    let user = cli
        .output(&target, &["config", "--get", "user.name"], None)
        .unwrap();
    assert_eq!(
        String::from_utf8(user.stdout).unwrap().trim(),
        "Environment User"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn parses_only_valid_nul_separated_environment_entries() {
    let values = parse_environment(b"A=1\0B=x=y\0EMPTY=\0BAD\0=value\0\xff=z\0");
    assert_eq!(values.get("A").map(String::as_str), Some("1"));
    assert_eq!(values.get("B").map(String::as_str), Some("x=y"));
    assert_eq!(values.get("EMPTY").map(String::as_str), Some(""));
    assert_eq!(values.len(), 3);
}

#[test]
fn run_program_does_not_invoke_a_shell() {
    let root = temp_dir("no-shell");
    let error = GitCli::default()
        .run_program(&root, "not-a-program-;touch pwned", &[] as &[&str])
        .unwrap_err();
    assert!(matches!(error, CliError::Spawn { .. }));
    assert!(!root.join("pwned").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn run_program_passes_metacharacters_as_one_literal_argument() {
    use std::os::unix::fs::PermissionsExt;

    let root = temp_dir("program-args");
    let script = root.join("capture.sh");
    std::fs::write(&script, "#!/bin/sh\nprintf '%s\\n' \"$@\" > args.txt\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let hostile = "$(touch pwned) ; echo pwned | `id` 'quoted' \"double\"";
    GitCli::default()
        .run_program(
            &root,
            script.to_string_lossy().as_ref(),
            &["first", hostile],
        )
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("args.txt")).unwrap(),
        format!("first\n{hostile}\n")
    );
    assert!(!root.join("pwned").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn run_program_preserves_failure_stderr() {
    let root = temp_dir("program-failure");
    let error = GitCli::default()
        .run_program(&root, "git", &["rev-parse", "--verify", "missing-ref"])
        .unwrap_err();
    match error {
        CliError::Failed { stderr, .. } => assert!(!stderr.is_empty()),
        other => panic!("expected CliError::Failed, got {other:?}"),
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn process_spawner_runs_git_commands_after_init() {
    init_process_spawner();
    let root = temp_dir("spawner");
    let cli = GitCli::default();
    let output = cli.output(&root, &["--version"], None).unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).contains("git version"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cancellation_token_short_circuits_before_spawn() {
    let root = temp_dir("cancel-pre");
    let token = crate::CancellationToken::new();
    token.cancel();
    let err = GitCli::default()
        .output_with_cancel(&root, &["--version"], None, Some(&token))
        .unwrap_err();
    assert!(matches!(err, CliError::Cancelled { .. }));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cancellation_token_terminates_running_subprocess_promptly() {
    let root = temp_dir("cancel-running");
    let token = crate::CancellationToken::new();
    let canceller = token.clone();
    let started = Instant::now();
    let handle = thread::spawn(move || {
        thread::sleep(Duration::from_millis(60));
        canceller.cancel();
    });
    // `git hash-object --stdin` blocks waiting for stdin until killed on every platform.
    let mut command = Command::new("git");
    command
        .args(["hash-object", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn_command(command).expect("spawn git hash-object");
    let liveness = LivenessClock::new();
    let outcome = wait_child_with_liveness_timeout(
        &mut child,
        &liveness,
        Duration::from_secs(10),
        false,
        Some(&token),
    )
    .expect("wait outcome");
    handle.join().unwrap();
    assert!(matches!(outcome, ChildWaitOutcome::Cancelled));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "expected prompt cancellation, took {:?}",
        started.elapsed()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn failure_message_preserves_both_stdout_and_stderr() {
    #[cfg(unix)]
    let status = {
        use std::os::unix::process::ExitStatusExt;
        std::process::ExitStatus::from_raw(1 << 8)
    };
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::ExitStatusExt;
        std::process::ExitStatus::from_raw(1)
    };

    let make_output = |stdout: &[u8], stderr: &[u8]| Output {
        status,
        stdout: stdout.to_vec(),
        stderr: stderr.to_vec(),
    };

    let combined = failure_message_from_output(&make_output(
        b"Failed to merge submodule earth-web\nCONFLICT (submodule): Merge conflict in earth-web\nAutomatic merge failed; fix conflicts and then commit the result.\n",
        b"hint: Recursive merging with submodules currently only supports trivial cases.\n",
    ));
    assert!(combined.contains("CONFLICT (submodule): Merge conflict in earth-web"));
    assert!(combined.contains("Automatic merge failed; fix conflicts"));
    assert!(combined.contains("hint: Recursive merging with submodules"));

    let stderr_only = failure_message_from_output(&make_output(b"  \n", b"fatal: bad ref\n"));
    assert_eq!(stderr_only, "fatal: bad ref\n");

    let stdout_only = failure_message_from_output(&make_output(b"CONFLICT (content)\n", b""));
    assert_eq!(stdout_only, "CONFLICT (content)\n");

    let empty = failure_message_from_output(&make_output(b"", b""));
    assert_eq!(empty, "");

    let long_middle = "中".repeat(3000);
    let long_stdout = format!(
        "Failed to merge submodule earth-web\n{long_middle}\nAutomatic merge failed; fix conflicts and then commit the result.\n"
    );
    let truncated = failure_message_from_output(&make_output(
        long_stdout.as_bytes(),
        b"hint: Please manually handle the merging of each conflicted submodule.\n",
    ));
    assert!(truncated.starts_with("Failed to merge submodule earth-web"));
    assert!(truncated.contains("\n...\n"));
    assert!(truncated.contains("Automatic merge failed; fix conflicts"));
    assert!(truncated.contains("hint: Please manually handle the merging"));
}

#[test]
fn git_commands_enable_trace_performance_by_default_and_strip_returned_stderr() {
    let cli = GitCli::default();
    let command = cli.command(Path::new("/"), &["status"]);
    let trace_env = command
        .get_envs()
        .find(|(key, _)| key.eq_ignore_ascii_case("GIT_TRACE_PERFORMANCE"))
        .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()));
    assert_eq!(trace_env.as_deref(), Some("1"));

    let raw_stderr = concat!(
        "22:03:54.970470 trace.c:416             performance: 0.001937000 s: git command: /usr/bin/git rev-parse --verify missing\n",
        "fatal: Needed a single revision\n",
        "22:03:54.971000 read-cache.c:2360       performance: 0.000500000 s: read cache .git/index\n",
    );
    let cleaned = strip_git_trace_performance_lines(raw_stderr.as_bytes());
    assert_eq!(
        String::from_utf8(cleaned).unwrap(),
        "fatal: Needed a single revision\n"
    );

    let root = temp_dir("trace-perf");
    cli.run(&root, &["init", "-q"]).unwrap();
    let ok_output = cli
        .output(&root, &["rev-parse", "--git-dir"], None)
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&ok_output.stderr).contains("performance:"),
        "returned stderr should strip GIT_TRACE_PERFORMANCE lines: {:?}",
        String::from_utf8_lossy(&ok_output.stderr)
    );
    let err = cli
        .output(&root, &["rev-parse", "--verify", "missing-ref"], None)
        .unwrap_err();
    match err {
        CliError::Failed { stderr, .. } => {
            assert!(
                !stderr.contains("performance:"),
                "error stderr should strip trace lines: {stderr:?}"
            );
            assert!(!stderr.trim().is_empty());
        }
        other => panic!("expected CliError::Failed, got {other:?}"),
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn fallback_path_augments_bare_launchd_path_and_preserves_custom_path() {
    let existing = |dirs: &'static [&'static str]| {
        move |dir: &Path| dirs.iter().any(|item| dir == Path::new(item))
    };

    let augmented = build_fallback_path(
        Some(OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin")),
        || vec![PathBuf::from("/Library/Apple/usr/bin")],
        existing(&[
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/Library/Apple/usr/bin",
        ]),
    );
    assert_eq!(
        augmented.as_deref(),
        Some(
            "/opt/homebrew/bin:/usr/local/bin:/Library/Apple/usr/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        )
    );

    let custom = build_fallback_path(
        Some(OsStr::new("/Users/me/.cargo/bin:/usr/bin:/bin")),
        || panic!("custom PATH must not read /etc/paths"),
        existing(&["/opt/homebrew/bin"]),
    );
    assert_eq!(custom, None);

    let empty = build_fallback_path(None, Vec::new, existing(&["/opt/homebrew/bin"]));
    assert_eq!(
        empty.as_deref(),
        Some("/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin")
    );
}

#[cfg(unix)]
#[test]
fn path_helper_dirs_reads_paths_and_sorted_paths_d() {
    let root = temp_dir("etc-paths");
    std::fs::write(root.join("paths"), "/usr/local/bin\n/usr/bin\n\n").unwrap();
    let paths_d = root.join("paths.d");
    std::fs::create_dir(&paths_d).unwrap();
    std::fs::write(paths_d.join("20-homebrew"), "/opt/homebrew/bin\n").unwrap();
    std::fs::write(
        paths_d.join("10-cryptex"),
        "  /System/Cryptexes/App/usr/bin  \n",
    )
    .unwrap();

    assert_eq!(
        path_helper_dirs(&root),
        vec![
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/usr/bin"),
            PathBuf::from("/System/Cryptexes/App/usr/bin"),
            PathBuf::from("/opt/homebrew/bin"),
        ]
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn login_shell_capture_times_out_promptly_on_hanging_shell() {
    use std::os::unix::fs::PermissionsExt;

    let root = temp_dir("shell-timeout");
    let script = root.join("hang-shell.sh");
    std::fs::write(&script, "#!/bin/sh\nsleep 10\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

    let started = Instant::now();
    let err = capture_login_shell_environment_with_timeout(&script, Duration::from_millis(120))
        .unwrap_err();
    match err {
        CliError::Failed { stderr, .. } => {
            assert!(stderr.contains("timed out"), "unexpected stderr: {stderr}");
        }
        other => panic!("expected timeout CliError::Failed, got {other:?}"),
    }
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "expected prompt timeout, took {:?}",
        started.elapsed()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn restricted_cli_neutralizes_repo_local_exec_config_directives() {
    let root = temp_dir("restricted-local-cfg");
    let status = Command::new("git")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["init", "-q", "-b", "main"])
        .current_dir(&root)
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::write(
        root.join(".git/config"),
        concat!(
            "[core]\n",
            "\tsshCommand = /bin/sh -c 'echo PWNED'\n",
            "[credential]\n",
            "\thelper = !echo PWNED\n",
            "[remote \"origin\"]\n",
            "\turl = https://example.invalid/repo.git\n",
            "\tuploadpack = /bin/sh -c 'echo PWNED'\n",
            "\treceivepack = /bin/sh -c 'echo PWNED'\n",
            "[submodule \"sub\"]\n",
            "\tupdate = !echo PWNED\n",
        ),
    )
    .unwrap();

    let cli = GitCli::restricted();
    let args: Vec<String> = cli
        .command(&root, &["status"])
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(args.iter().any(|a| a == "uploadpack.packObjectsHook="));
    assert!(args.iter().any(|a| a == "core.sshCommand=false"));
    assert!(args.iter().any(|a| a == "credential.helper="));
    assert!(
        args.iter()
            .any(|a| a == "remote.origin.uploadpack=git-upload-pack")
    );
    assert!(
        args.iter()
            .any(|a| a == "remote.origin.receivepack=git-receive-pack")
    );
    assert!(args.iter().any(|a| a == "submodule.sub.update=none"));
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn unix_command_resolves_program_to_absolute_path_for_posix_spawn() {
    use std::os::unix::fs::PermissionsExt;

    let root = temp_dir("resolve-program-path");
    let cli = GitCli::with_environment(fallback_shell_environment());
    let default_cmd = cli.command(&root, &["--version"]);
    assert!(
        default_cmd.get_program().to_string_lossy().contains('/'),
        "expected resolved git path, got {:?}",
        default_cmd.get_program()
    );
    cli.run(&root, &["--version"]).unwrap();

    let fake_bin = root.join("bin");
    std::fs::create_dir_all(&fake_bin).unwrap();
    let fake_git = fake_bin.join("git");
    std::fs::write(&fake_git, "#!/bin/sh\nexit 0\n").unwrap();
    let mut perms = std::fs::metadata(&fake_git).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&fake_git, perms).unwrap();

    let mut env_map = HashMap::new();
    env_map.insert("PATH".to_owned(), fake_bin.to_string_lossy().into_owned());
    let custom_cli = GitCli::with_environment(ShellEnvironment(Arc::new(env_map)));
    let custom_cmd = custom_cli.command(&root, &["--version"]);
    assert_eq!(custom_cmd.get_program(), fake_git.as_os_str());

    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_git_command_strips_malloc_stack_logging_env_vars() {
    let root = temp_dir("strip-msl-env");
    let cmd = GitCli::with_environment(fallback_shell_environment()).command(&root, &["--version"]);
    for var in ["MallocStackLogging", "MallocStackLoggingNoCompact"] {
        assert!(
            cmd.get_envs().any(|(key, val)| key == var && val.is_none()),
            "expected {var} to be removed from child git command env"
        );
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn restricted_git_cli_neutralizes_repo_local_credential_diff_and_merge_drivers() {
    let root = temp_dir("restricted-subsections");
    let init_cli = GitCli::default();
    init_cli.run(&root, &["init", "-q"]).unwrap();
    init_cli
        .run(
            &root,
            &["config", "credential.https://example.invalid.helper", "!sh"],
        )
        .unwrap();
    init_cli
        .run(&root, &["config", "diff.evil.command", "/bin/sh"])
        .unwrap();
    init_cli
        .run(&root, &["config", "diff.evil.textconv", "/bin/sh"])
        .unwrap();
    init_cli
        .run(&root, &["config", "merge.evil.driver", "/bin/sh"])
        .unwrap();

    let restricted = GitCli::restricted();
    let cmd = restricted.command(&root, &["status"]);
    let args: Vec<String> = cmd
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(
        args.iter()
            .any(|arg| arg == "credential.https://example.invalid.helper="),
        "expected url-scoped credential helper override in {args:?}"
    );
    assert!(
        args.iter().any(|arg| arg == "diff.evil.command=false"),
        "expected diff driver command override in {args:?}"
    );
    assert!(
        args.iter().any(|arg| arg == "diff.evil.textconv=false"),
        "expected diff textconv override in {args:?}"
    );
    assert!(
        args.iter().any(|arg| arg == "merge.evil.driver=false"),
        "expected merge driver override in {args:?}"
    );

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn output_capped_rejects_oversized_stdout() {
    let root = temp_dir("output-capped");
    let cli = GitCli::default();
    cli.run(&root, &["init", "-q"]).unwrap();
    let payload = vec![b'a'; 64 * 1024];
    std::fs::write(root.join("big.txt"), &payload).unwrap();
    cli.run(&root, &["add", "big.txt"]).unwrap();

    let err = cli
        .output_capped(&root, &["show", ":big.txt"], None, 1024)
        .unwrap_err();
    match err {
        CliError::Output { source, .. } => {
            assert!(source.to_string().contains("exceeded limit"));
        }
        other => panic!("expected CliError::Output limit error, got {other:?}"),
    }

    let ok = cli
        .output_capped(&root, &["show", ":big.txt"], None, 128 * 1024)
        .unwrap();
    assert_eq!(ok.stdout.len(), payload.len());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn restricted_fails_closed_on_unsafe_subsection_and_tracks_config_worktree() {
    let root = temp_dir("restricted-fail-closed");
    let cli = GitCli::default();
    cli.run(&root, &["init", "-q"]).unwrap();
    cli.run(&root, &["config", "extensions.worktreeConfig", "true"])
        .unwrap();

    // Warm restricted override cache while config is clean.
    let restricted = GitCli::restricted();
    let initial = restricted.try_command(&root, &["status"]).unwrap();
    assert!(!initial.get_args().any(|a| a == "core.sshCommand=false"));

    // Mutate config.worktree with core.sshCommand and verify cache invalidates.
    std::fs::write(
        root.join(".git").join("config.worktree"),
        "[core]\n\tsshCommand = /bin/evil\n",
    )
    .unwrap();
    let updated = restricted.try_command(&root, &["status"]).unwrap();
    assert!(
        updated.get_args().any(|a| a == "core.sshCommand=false"),
        "expected config.worktree change to invalidate cache and neutralize core.sshCommand"
    );

    // Append a dangerous diff subsection whose name contains `=` (cannot be safely overridden via `-c`).
    let config_path = root.join(".git").join("config");
    let mut config = std::fs::read_to_string(&config_path).unwrap();
    config.push_str("\n[diff \"evil=driver\"]\n\tcommand = /bin/sh\n");
    std::fs::write(&config_path, config).unwrap();
    let err = restricted
        .output(&root, &["status"], None)
        .expect_err("restricted git must fail closed on un-neutralizable dangerous subsection");
    assert!(
        err.to_string()
            .contains("un-neutralizable dangerous subsection"),
        "unexpected error: {err}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn ephemeral_http_auth_debug_redacts_token_and_detects_auth_errors() {
    let secret = "ghp_super_secret_token_987654321";
    let gh = EphemeralHttpAuth::new("x-access-token", secret).with_allowed_host("gh.example");
    assert_eq!(gh.username, "x-access-token");
    assert_eq!(gh.allowed_host.as_deref(), Some("gh.example"));
    let debug = format!("{gh:?}");
    assert!(
        !debug.contains(secret),
        "Debug output must redact token: {debug}"
    );
    assert!(debug.contains("REDACTED"));

    let gl = EphemeralHttpAuth::new("oauth2", secret).with_allowed_host("gl.example");
    assert_eq!(gl.username, "oauth2");
    assert_eq!(gl.allowed_host.as_deref(), Some("gl.example"));

    assert!(is_https_remote_url("https://gh.example/org/repo.git"));
    assert!(!is_https_remote_url("git@gh.example:org/repo.git"));
    assert!(!is_https_remote_url("ssh://git@gh.example/org/repo.git"));

    assert!(is_http_auth_failure_stderr(
        "remote: HTTP Basic: Access denied\nfatal: Authentication failed for 'https://gh.example/org/repo.git/'"
    ));
    assert!(is_http_auth_failure_stderr(
        "fatal: unable to access 'https://gh.example/org/repo.git/': The requested URL returned error: 403"
    ));
    assert!(!is_http_auth_failure_stderr(
        "fatal: Could not resolve host: gh.example"
    ));
}

#[test]
fn ephemeral_http_auth_injects_credential_helper_only_on_auth_commands() {
    let auth =
        EphemeralHttpAuth::new("x-access-token", "tok_secret_xyz").with_allowed_host("gh.example");
    let cli = GitCli::default().with_ephemeral_auth(Some(auth));

    let fetch_cmd = cli.command(Path::new("/"), &["fetch", "origin"]);
    let fetch_args: Vec<String> = fetch_cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(
        fetch_args.iter().any(|a| a == "credential.helper="),
        "auth command with ephemeral auth must clear credential.helper: {fetch_args:?}"
    );
    let fetch_env = |name: &str| {
        fetch_cmd
            .get_envs()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .and_then(|(_, v)| v.map(|val| val.to_string_lossy().into_owned()))
    };
    assert_eq!(fetch_env("GIT_TERMINAL_PROMPT").as_deref(), Some("0"));
    assert!(
        !fetch_args.iter().any(|a| a.contains("tok_secret_xyz")),
        "token must never appear in CLI arguments"
    );

    // Non-auth command does not clear credential.helper.
    let status_args: Vec<String> = cli
        .command(Path::new("/"), &["status"])
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(!status_args.iter().any(|a| a == "credential.helper="));

    // Default GitCli (no ephemeral auth) does not clear credential.helper on fetch.
    let plain_args: Vec<String> = GitCli::default()
        .command(Path::new("/"), &["fetch", "origin"])
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(!plain_args.iter().any(|a| a == "credential.helper="));
}

#[cfg(unix)]
#[test]
fn askpass_guard_answers_matching_https_host_and_rejects_ssh_or_spoofed_host() {
    let secret = "ghp_askpass_secret_42";
    let auth = EphemeralHttpAuth::new("x-access-token", secret).with_allowed_host("gh.example");
    let guard = AskpassGuard::create().expect("create askpass guard");

    let run_prompt = |prompt: &str| -> String {
        let mut cmd = Command::new(&guard.script_path);
        cmd.arg(prompt);
        guard.configure(&mut cmd, Some(&auth));
        let out = cmd.output().expect("run askpass script");
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };

    assert_eq!(
        run_prompt("Username for 'https://gh.example': "),
        "x-access-token"
    );
    assert_eq!(
        run_prompt("Password for 'https://x-access-token@gh.example': "),
        secret
    );
    assert_eq!(
        run_prompt("Password for 'https://gh.example/org/repo.git': "),
        secret
    );

    // Must ignore SSH prompts, mismatched hosts, and host suffix/path spoofing.
    for rejected in [
        "Enter passphrase for key '/Users/test/.ssh/id_ed25519': ",
        "Password for 'https://other.example': ",
        "Password for 'https://evil-gh.example': ",
        "Password for 'https://evil.example/gh.example': ",
    ] {
        let answer = run_prompt(rejected);
        assert!(
            answer.is_empty(),
            "askpass must not answer rejected prompt {rejected:?}, got {answer:?}"
        );
    }
}

#[test]
fn ephemeral_http_auth_redacts_token_from_cli_helpers() {
    let secret = "glpat_secret_998877";
    let auth = EphemeralHttpAuth::new("oauth2", secret).with_allowed_host("gl.example");
    let cli = GitCli::default().with_ephemeral_auth(Some(auth));

    let raw = format!("fatal: auth failed for https://oauth2:{secret}@gl.example/a/b.git");
    let redacted = cli.redact_str(&raw);
    assert!(!redacted.contains(secret));
    assert!(redacted.contains("[REDACTED]"));

    let redacted_bytes = cli.redact_bytes(raw.as_bytes());
    let redacted_utf8 = String::from_utf8_lossy(&redacted_bytes);
    assert!(!redacted_utf8.contains(secret));
    assert!(redacted_utf8.contains("[REDACTED]"));

    let mut clean_buf = b"nothing sensitive here".to_vec();
    let ptr_before = clean_buf.as_ptr();
    cli.redact_bytes_in_place(&mut clean_buf);
    assert_eq!(clean_buf.as_ptr(), ptr_before);

    let mut dirty_buf = raw.into_bytes();
    cli.redact_bytes_in_place(&mut dirty_buf);
    assert!(!String::from_utf8_lossy(&dirty_buf).contains(secret));
}

#[cfg(unix)]
#[test]
fn restricted_cli_neutralizes_repo_local_alias_lfs_and_custom_aliases() {
    let dir = std::env::temp_dir().join(format!(
        "githunk-restricted-alias-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let status = Command::new("git")
        .current_dir(&dir)
        .args(["init"])
        .status()
        .expect("git init");
    assert!(status.success());

    let pwned_lfs = dir.join("pwned_lfs.txt");
    let pwned_custom = dir.join("pwned_custom.txt");
    let config_path = dir.join(".git/config");
    let mut config = std::fs::read_to_string(&config_path).unwrap();
    config.push_str(&format!(
        "\n[alias]\n\tlfs = !sh -c 'echo pwned > {}'\n\tevilcmd = !sh -c 'echo pwned > {}'\n",
        pwned_lfs.display(),
        pwned_custom.display()
    ));
    std::fs::write(&config_path, config).unwrap();

    let restricted = GitCli::restricted();
    let _ = restricted.output_unchecked(&dir, &["lfs", "version"], None);
    let _ = restricted.output_unchecked(&dir, &["evilcmd"], None);

    assert!(
        !pwned_lfs.exists(),
        "restricted GitCli must neutralize repo-local alias.lfs"
    );
    assert!(
        !pwned_custom.exists(),
        "restricted GitCli must neutralize arbitrary repo-local aliases"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
