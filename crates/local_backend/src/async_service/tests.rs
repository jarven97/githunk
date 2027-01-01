use super::*;
use futures::StreamExt as _;
use githunk_backend::RefreshSnapshotRequest;
use githunk_backend::RefreshSnapshotSmartOutcome;
use githunk_git_core::{CancellationToken, HistoryVisibility};
use std::process::Command;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

struct TempGitRepo(PathBuf);

impl TempGitRepo {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "githunk-async-service-{label}-{}-{nonce}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        let run = |args: &[&str]| {
            let status = Command::new("git")
                .args(args)
                .current_dir(&path)
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.name", "Tester"]);
        run(&["config", "user.email", "tester@example.com"]);
        run(&["config", "commit.gpgsign", "false"]);
        std::fs::write(path.join("README.md"), "hello\n").unwrap();
        run(&["add", "README.md"]);
        run(&["commit", "-m", "initial commit"]);
        Self(path)
    }
}

impl Drop for TempGitRepo {
    fn drop(&mut self) {
        githunk_git_core::evict_cached_repo(&self.0, None);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn async_service_opens_stages_diffs_commits_and_evicts() {
    let repo = TempGitRepo::new("core");
    let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
    let bundle = service.into_bundle();
    assert_eq!(bundle.origin, RepoOrigin::Local);
    assert!(bundle.capabilities.supports_watch);
    assert!(bundle.capabilities.supports_blame);

    futures::executor::block_on(async {
        let resolved = bundle
            .read
            .resolve_repository_target(repo.0.clone())
            .await
            .unwrap();
        let ctx = bundle
            .read
            .open_repo_context(resolved.root_work_dir.clone())
            .await
            .unwrap();
        let (snapshot, _) = bundle
            .read
            .load_snapshot_with_parents(ctx.work_dir.clone(), Vec::new())
            .await
            .unwrap();
        let head = snapshot.head.expect("head oid");
        let history = bundle
            .read
            .load_history_first_page_fast(ctx.clone(), head, 50, HistoryVisibility::default())
            .await
            .unwrap();
        assert_eq!(history.commits.len(), 1);

        std::fs::write(ctx.work_dir.join("README.md"), "hello\nworld\n").unwrap();
        let (snapshot, _) = bundle
            .read
            .load_snapshot_with_parents(ctx.work_dir.clone(), Vec::new())
            .await
            .unwrap();
        assert_eq!(snapshot.changes.len(), 1);

        bundle
            .write
            .stage_file(ctx.clone(), PathBuf::from("README.md"))
            .await
            .unwrap();
        let (staged_snap, _) = bundle
            .read
            .load_snapshot_with_parents(ctx.work_dir.clone(), Vec::new())
            .await
            .unwrap();
        let diffs = bundle
            .read
            .load_worktree_file_diffs(ctx.clone(), staged_snap.changes.clone(), true)
            .await
            .unwrap();
        assert_eq!(diffs.len(), 1);
        assert!(diffs[0].patch.contains("+world"));

        bundle
            .write
            .commit(ctx.clone(), "second commit".to_owned(), false, false)
            .await
            .unwrap();
        let history = bundle
            .read
            .load_history_page_with_visibility(ctx.clone(), 50, HistoryVisibility::default())
            .await
            .unwrap();
        assert_eq!(history.commits.len(), 2);

        let blame = bundle
            .advanced
            .load_file_blame(ctx.clone(), None, PathBuf::from("README.md"))
            .await
            .unwrap();
        assert_eq!(blame.lines.len(), 2);

        bundle
            .read
            .evict_repo_cache(&ctx.work_dir, Some(&ctx.common_dir));
    });
}

#[test]
fn async_watch_subscribe_emits_change_and_stops_on_drop() {
    let repo = TempGitRepo::new("watch");
    let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
    let bundle = service.into_bundle();

    futures::executor::block_on(async {
        let ctx = bundle.read.open_repo_context(repo.0.clone()).await.unwrap();
        let mut sub = bundle
            .watch
            .subscribe(vec![ctx.work_dir.clone(), ctx.git_dir.clone()])
            .await
            .unwrap();
        std::fs::write(ctx.work_dir.join("watch_probe.txt"), "changed\n").unwrap();
        let first = sub.events.next().await;
        assert!(first.is_some(), "expected watch event on worktree write");
        drop(sub);
    });
}

#[test]
fn set_cli_propagates_to_linked_activity_backend_and_discovery_works() {
    let repo = TempGitRepo::new("async-activity");
    let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
    let activity = service.activity_backend();

    let mut custom_env = HashMap::new();
    custom_env.insert("PATH".to_owned(), "/custom/bin".to_owned());
    let custom_cli =
        GitCli::with_environment(githunk_git_core::ShellEnvironment(Arc::new(custom_env)));
    service.set_cli(custom_cli);
    assert_eq!(
        activity
            .cli()
            .environment()
            .0
            .get("PATH")
            .map(String::as_str),
        Some("/custom/bin")
    );
    service.set_cli(GitCli::default());

    let canonical_repo = githunk_util::path::canonicalize_path(&repo.0)
        .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(&repo.0));
    let sync_resolved = service
        .try_resolve_repository_target_sync(&repo.0)
        .expect("local sync fast path returns Some")
        .unwrap();
    assert_eq!(sync_resolved.root_work_dir, canonical_repo);

    let discovered = futures::executor::block_on(async {
        service
            .discover_workspace_repositories(repo.0.clone())
            .await
            .unwrap()
    });
    assert_eq!(discovered, vec![canonical_repo]);

    futures::executor::block_on(async {
        let entries = activity.resolve_repositories(vec![repo.0.clone()]).await;
        assert_eq!(entries.len(), 1);
        let ctx = match &entries[0].status {
            githunk_backend::ActivityRepoStatus::Ready { context, .. } => context.clone(),
            other => panic!("expected Ready entry, got {other:?}"),
        };
        let first = activity
            .scan_headers_incremental(
                ctx.clone(),
                ActivityBranchScope::LocalBranchesAndHead,
                false,
                None,
            )
            .await
            .unwrap();
        let scan = match first {
            IncrementalHeaderScanOutcome::Updated(scan) => scan,
            other => panic!("expected initial Updated scan, got {other:?}"),
        };
        assert_eq!(scan.commits.len(), 1);

        let unchanged = activity
            .scan_headers_incremental(
                ctx.clone(),
                ActivityBranchScope::LocalBranchesAndHead,
                false,
                Some(scan.refs_fingerprint),
            )
            .await
            .unwrap();
        assert!(matches!(unchanged, IncrementalHeaderScanOutcome::Unchanged));

        let stats = activity
            .scan_line_stats_for_oids(ctx.clone(), vec![scan.commits[0].oid])
            .await
            .unwrap();
        assert!(stats.contains_key(&scan.commits[0].oid));

        let details = activity
            .load_commits_summary(ctx, vec![scan.commits[0].oid], false)
            .await
            .unwrap();
        assert_eq!(details.len(), 1);
        assert_eq!(details[0].subject, "initial commit");
    });
}

#[test]
fn refresh_snapshot_smart_reports_real_queue_wait_time() {
    let repo = TempGitRepo::new("queue-wait");
    let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
    let worker_count = githunk_executor::repo_load_worker_threads();

    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let mut release_txs = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let started_tx = started_tx.clone();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        release_txs.push(release_tx);
        GithunkExecutor::global().spawn(GithunkExecutorPool::RepoLoad, move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        });
    }
    for _ in 0..worker_count {
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("repo load worker should start blocker");
    }

    let enqueue_time = std::time::Instant::now();
    let fut = service.refresh_snapshot_smart(RefreshSnapshotRequest {
        path: repo.0.clone(),
        parent_stack: Vec::new(),
        previous_snapshot: None,
        scope: None,
        scan_other_worktrees: false,
        allow_try_read_gate: false,
        probe: None,
        cancel: CancellationToken::new(),
    });

    while enqueue_time.elapsed() < Duration::from_millis(20) {
        std::thread::sleep(Duration::from_millis(5));
    }
    for tx in release_txs {
        let _ = tx.send(());
    }

    let outcome = futures::executor::block_on(fut).unwrap();
    match outcome {
        RefreshSnapshotSmartOutcome::Snapshot { queue_ms, .. } => {
            assert!(
                queue_ms >= 1,
                "expected queue_ms to reflect non-zero worker-pool wait, got {queue_ms}ms"
            );
        }
        other => panic!("expected Snapshot outcome, got {other:?}"),
    }
}

#[test]
fn history_page_pool_isolates_large_windows_to_background_pool() {
    assert_eq!(
        history_page_pool(githunk_core::HISTORY_FIRST_PAGE_SIZE),
        GithunkExecutorPool::RepoLoad
    );
    assert_eq!(
        history_page_pool(githunk_core::HISTORY_FIRST_PAGE_SIZE + 1),
        GithunkExecutorPool::BackgroundHistory
    );
    assert_eq!(
        history_page_pool(githunk_core::HISTORY_INITIAL_WINDOW),
        GithunkExecutorPool::BackgroundHistory
    );
}

#[test]
fn git_stamps_matches_individual_stamp_helpers() {
    let repo = TempGitRepo::new("single-pass-stamps");
    let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
    futures::executor::block_on(async {
        let ctx = service.open_repo_context(repo.0.clone()).await.unwrap();
        let (combined_git, combined_meta) = service.git_stamps(ctx.clone()).await.unwrap();
        let single_git = service
            .git_index_and_metadata_stamp(ctx.clone())
            .await
            .unwrap();
        let single_meta = service.git_metadata_stamp(ctx).await.unwrap();
        assert_eq!(combined_git, single_git);
        assert_eq!(combined_meta, single_meta);
    });
}

#[test]
fn refresh_snapshot_smart_coalesces_superseded_queued_requests_for_same_repo() {
    let repo = TempGitRepo::new("coalesce-refresh");
    let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
    let worker_count = githunk_executor::repo_load_worker_threads();

    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let mut release_txs = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let started_tx = started_tx.clone();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        release_txs.push(release_tx);
        GithunkExecutor::global().spawn(GithunkExecutorPool::RepoLoad, move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        });
    }
    for _ in 0..worker_count {
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("repo load worker should start blocker");
    }

    let make_req = || RefreshSnapshotRequest {
        path: repo.0.clone(),
        parent_stack: Vec::new(),
        previous_snapshot: None,
        scope: None,
        scan_other_worktrees: false,
        allow_try_read_gate: false,
        probe: None,
        cancel: CancellationToken::new(),
    };

    let first = service.refresh_snapshot_smart(make_req());
    let second = service.refresh_snapshot_smart(make_req());

    for tx in release_txs {
        let _ = tx.send(());
    }

    let (first_res, second_res) = futures::executor::block_on(futures::future::join(first, second));
    assert!(
        matches!(first_res, Err(BackendError::Cancelled)),
        "expected superseded queued refresh to cancel before executing, got {first_res:?}"
    );
    assert!(
        matches!(second_res, Ok(RefreshSnapshotSmartOutcome::Snapshot { .. })),
        "expected latest queued refresh to succeed, got {second_res:?}"
    );
}

#[test]
fn load_history_first_page_fast_reports_real_queue_and_walk_timings() {
    let repo = TempGitRepo::new("history-queue-wait");
    let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
    let (ctx, head) = futures::executor::block_on(async {
        let ctx = service.open_repo_context(repo.0.clone()).await.unwrap();
        let (snap, _) = service
            .load_snapshot_with_parents(ctx.work_dir.clone(), Vec::new())
            .await
            .unwrap();
        (ctx, snap.head.expect("head oid"))
    });

    let worker_count = githunk_executor::repo_load_worker_threads();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let mut release_txs = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let started_tx = started_tx.clone();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        release_txs.push(release_tx);
        GithunkExecutor::global().spawn(GithunkExecutorPool::RepoLoad, move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        });
    }
    for _ in 0..worker_count {
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("repo load worker should start blocker");
    }

    let fut = service.load_history_first_page_fast(
        ctx,
        head,
        githunk_core::HISTORY_FIRST_PAGE_SIZE,
        HistoryVisibility::default(),
    );
    std::thread::sleep(Duration::from_millis(30));
    for tx in release_txs {
        let _ = tx.send(());
    }

    let history = futures::executor::block_on(fut).unwrap();
    assert!(
        history.timings.queue_ms >= 15,
        "expected history.timings.queue_ms >= 15ms, got {}ms",
        history.timings.queue_ms
    );
}

#[test]
fn binary_diff_ref_tracks_inline_and_large_locators_and_load_blob_bytes_enforces_limit() {
    use githunk_core::{BinaryBlobLocator, ChangeKind, FileChange};
    use githunk_git_core::{RepoContextExt as _, load_commit_file_diff};

    let repo = TempGitRepo::new("binary-diff-ref");
    let ctx = githunk_git_core::RepoContext::open(&repo.0).unwrap();
    let bin_bytes = b"\x00%PDF-1.7\x00binary".to_vec();
    std::fs::write(repo.0.join("doc.pdf"), &bin_bytes).unwrap();
    let run = |args: &[&str]| {
        let status = Command::new("git")
            .args(args)
            .current_dir(&repo.0)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    };
    run(&["add", "doc.pdf"]);
    run(&["commit", "-qm", "add pdf"]);
    let head_hex = String::from_utf8(
        std::process::Command::new("git")
            .current_dir(&repo.0)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let head = githunk_core::parse_oid(head_hex.trim()).unwrap();
    let change = FileChange {
        path: Path::new("doc.pdf").to_path_buf(),
        old_path: None,
        staged: Some(ChangeKind::Added),
        unstaged: None,
    };
    let commit_diff = load_commit_file_diff(&ctx, &head, &change).unwrap();
    let binary = commit_diff
        .binary
        .as_ref()
        .expect("binary ref populated for pdf");
    assert!(matches!(
        binary.after.as_ref().map(|s| &s.locator),
        Some(BinaryBlobLocator::InlineBytes(_))
    ));

    let blob_hex = String::from_utf8(
        std::process::Command::new("git")
            .current_dir(&repo.0)
            .args(["rev-parse", "HEAD:doc.pdf"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let blob_oid = githunk_core::parse_oid(blob_hex.trim()).unwrap();
    let svc = crate::LocalAsyncGitService::new(GitCli::default());
    let loaded = futures::executor::block_on(svc.load_blob_bytes(ctx.clone(), blob_oid, 1024))
        .expect("blob within limit");
    assert_eq!(loaded.as_slice(), bin_bytes.as_slice());

    let rejected = futures::executor::block_on(svc.load_blob_bytes(ctx, blob_oid, 4));
    assert!(rejected.is_err(), "oversized blob must be rejected");
}

#[test]
fn refresh_snapshot_smart_refs_only_scope_short_circuits_when_meta_stamp_unchanged() {
    let repo = TempGitRepo::new("refs-only-probe-short-circuit");
    let service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
    futures::executor::block_on(async {
        let initial = service
            .refresh_snapshot_smart(RefreshSnapshotRequest {
                path: repo.0.clone(),
                parent_stack: Vec::new(),
                previous_snapshot: None,
                scope: None,
                scan_other_worktrees: false,
                allow_try_read_gate: false,
                probe: None,
                cancel: CancellationToken::new(),
            })
            .await
            .unwrap();
        let (prev_snapshot, prev_git_stamp, prev_meta_stamp) = match initial {
            RefreshSnapshotSmartOutcome::Snapshot {
                snapshot,
                git_stamp,
                meta_stamp,
                ..
            } => (*snapshot, git_stamp, meta_stamp),
            other => panic!("expected initial Snapshot, got {other:?}"),
        };
        assert!(prev_meta_stamp.is_some());

        // Simulate a stale git_stamp (e.g. `.git/index` mtime differed) while
        // refs/HEAD metadata (`meta_stamp`) is completely unchanged. A refs-only
        // post-auto-fetch probe must short-circuit as Unchanged instead of
        // widening into a WORKTREE_FILES rescan.
        let outcome = service
            .refresh_snapshot_smart(RefreshSnapshotRequest {
                path: prev_snapshot.context.work_dir.clone(),
                parent_stack: Vec::new(),
                previous_snapshot: Some(prev_snapshot),
                scope: Some(githunk_core::WatchScope::REFS_OR_HEAD),
                scan_other_worktrees: false,
                allow_try_read_gate: true,
                probe: Some(githunk_backend::RefreshSnapshotProbe {
                    watcher_active: true,
                    prev_git_stamp: prev_git_stamp.map(|s| s.wrapping_add(1)),
                    prev_meta_stamp,
                }),
                cancel: CancellationToken::new(),
            })
            .await
            .unwrap();
        assert!(
            matches!(outcome, RefreshSnapshotSmartOutcome::Unchanged { .. }),
            "expected Unchanged for refs-only scope with matching meta_stamp, got {outcome:?}"
        );
    });
}
