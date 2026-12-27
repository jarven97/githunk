use super::*;

#[cfg(test)]
mod concurrency_and_conflict_tests {
    use super::*;
    use std::process::Command;

    fn run_git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .expect("spawn git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn init_conflicted_repo(root: &Path) {
        std::fs::create_dir_all(root).expect("create repo dir");
        run_git(root, &["init", "-b", "main"]);
        run_git(root, &["config", "user.name", "Test User"]);
        run_git(root, &["config", "user.email", "test@example.invalid"]);
        std::fs::write(root.join("conflict.txt"), "base\n").unwrap();
        run_git(root, &["add", "conflict.txt"]);
        run_git(root, &["commit", "-m", "base"]);

        run_git(root, &["checkout", "-b", "feature"]);
        std::fs::write(root.join("conflict.txt"), "feature\n").unwrap();
        run_git(root, &["commit", "-am", "feature change"]);

        run_git(root, &["checkout", "main"]);
        std::fs::write(root.join("conflict.txt"), "main\n").unwrap();
        run_git(root, &["commit", "-am", "main change"]);

        let merge_out = Command::new("git")
            .current_dir(root)
            .args(["merge", "feature"])
            .output()
            .expect("run git merge");
        assert!(
            !merge_out.status.success(),
            "merge must produce a conflict for test setup"
        );
    }

    #[test]
    fn repo_write_locks_share_mutex_per_repo_and_isolate_across_repos() {
        let state = ServerState::new(ServerConfig {
            allowed_root: Some(PathBuf::from("/tmp")),
            read_only: false,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        });
        let repo_a = PathBuf::from("/tmp/githunk-lock-a/.git");
        let repo_b = PathBuf::from("/tmp/githunk-lock-b/.git");

        let lock_a1 = state.repo_write_lock(&repo_a);
        let lock_a2 = state.repo_write_lock(&repo_a);
        let lock_b = state.repo_write_lock(&repo_b);

        assert!(
            Arc::ptr_eq(&lock_a1, &lock_a2),
            "same repo must share one write mutex"
        );
        assert!(
            !Arc::ptr_eq(&lock_a1, &lock_b),
            "different repos must not block each other"
        );

        let _guard_a = lock_a1.lock().unwrap();
        assert!(
            lock_a2.try_lock().is_err(),
            "second writer on same repo must serialize"
        );
        assert!(
            lock_b.try_lock().is_ok(),
            "writer on another repo must proceed concurrently"
        );
    }

    #[test]
    fn write_resolved_file_rejects_already_resolved_conflict_from_stale_session() {
        let base = std::env::temp_dir().join(format!(
            "githunk-conflict-guard-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = base.join("repo");
        init_conflicted_repo(&repo);

        let state = ServerState::new(ServerConfig {
            allowed_root: Some(base.clone()),
            read_only: false,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        });
        let session_a = state.new_session();
        let session_b = state.new_session();
        let repo_str = repo.to_string_lossy().into_owned();

        // Session A resolves and stages the conflict cleanly.
        state
            .dispatch(
                &session_a,
                RpcRequest::WriteResolvedFile {
                    repo_path: repo_str.clone(),
                    relative_path: "conflict.txt".into(),
                    content: "resolved by A\n".into(),
                },
            )
            .expect("first session should resolve active conflict");

        // Stale Session B tries to overwrite with its own resolution -> rejected.
        let err = state
            .dispatch(
                &session_b,
                RpcRequest::WriteResolvedFile {
                    repo_path: repo_str,
                    relative_path: "conflict.txt".into(),
                    content: "stale overwrite by B\n".into(),
                },
            )
            .expect_err("second session must be rejected after conflict was already resolved");
        assert_eq!(err.code, RpcErrorCode::GitError);
        assert!(
            err.message.contains("already resolved or aborted"),
            "unexpected error message: {}",
            err.message
        );

        // File content must still match Session A's resolution.
        let content = std::fs::read_to_string(repo.join("conflict.txt")).unwrap();
        assert_eq!(content, "resolved by A\n");
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod bg_fetch_dedup_tests {
    use super::*;

    fn test_server_state(read_only: bool) -> ServerState {
        ServerState::new(ServerConfig {
            allowed_root: Some(PathBuf::from("/tmp")),
            read_only,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        })
    }

    #[test]
    fn bg_fetch_single_flight_and_cooldown_deduplicate_per_repo() {
        let state = test_server_state(false);
        let repo_a = PathBuf::from("/tmp/githunk-bg-fetch-a/.git");
        let repo_b = PathBuf::from("/tmp/githunk-bg-fetch-b/.git");

        // First acquire succeeds; concurrent acquire on the same repo is deduplicated.
        let mut guard_a = state
            .try_acquire_bg_fetch(&repo_a)
            .expect("first acquire for repo A should succeed");
        assert!(
            state.try_acquire_bg_fetch(&repo_a).is_none(),
            "in-flight fetch for repo A must deduplicate"
        );
        // Independent repo is unaffected.
        let guard_b = state
            .try_acquire_bg_fetch(&repo_b)
            .expect("repo B should acquire independently");
        // Failed fetch (succeeded = false) does not trigger cooldown.
        drop(guard_b);
        assert!(
            state.try_acquire_bg_fetch(&repo_b).is_some(),
            "failed fetch should not block immediate retry"
        );

        // Successful fetch triggers short cooldown.
        guard_a.succeeded = true;
        drop(guard_a);
        assert!(
            state.try_acquire_bg_fetch(&repo_a).is_none(),
            "successful fetch should be deduplicated during cooldown window"
        );
    }

    #[test]
    fn fetch_background_is_rejected_on_read_only_server() {
        let state = test_server_state(true);
        let session = state.new_session();
        let err = state
            .dispatch(
                &session,
                RpcRequest::FetchBackground {
                    repo_path: "/tmp/any".into(),
                    timeout_secs: Some(15),
                },
            )
            .expect_err("read-only server must reject FetchBackground");
        assert_eq!(err.code, RpcErrorCode::ReadOnly);
    }

    #[test]
    fn plugin_rpc_routes_registered_handler_and_rejects_unknown_plugin() {
        struct EchoPlugin;

        impl PluginRpcHandler for EchoPlugin {
            fn plugin_id(&self) -> &'static str {
                "echo"
            }

            fn handle(
                &self,
                method: &str,
                payload: &[u8],
                ctx: PluginRpcContext<'_>,
            ) -> Result<RpcResponse, RpcError> {
                let body = String::from_utf8_lossy(payload);
                Ok(RpcResponse::Text(format!(
                    "{method}:{body}:ro={}",
                    ctx.read_only
                )))
            }
        }

        let state = test_server_state(true).with_plugin_rpc(EchoPlugin);
        let session = state.new_session();

        let ok = state
            .dispatch(
                &session,
                RpcRequest::PluginRpc {
                    plugin_id: "echo".into(),
                    method: "ping".into(),
                    payload: b"hello".to_vec(),
                },
            )
            .expect("registered plugin handler should respond");
        assert_eq!(ok, RpcResponse::Text("ping:hello:ro=true".into()));

        let err = state
            .dispatch(
                &session,
                RpcRequest::PluginRpc {
                    plugin_id: "missing".into(),
                    method: "ping".into(),
                    payload: Vec::new(),
                },
            )
            .expect_err("unregistered plugin must be rejected");
        assert_eq!(err.code, RpcErrorCode::InvalidRequest);
    }
}
