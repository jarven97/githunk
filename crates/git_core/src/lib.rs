pub mod activity;
pub mod bisect;
pub mod blame;
pub mod cli_runner;
pub mod commit_actions;
pub mod commit_store;
pub mod context;
pub mod diff_tree;
pub mod discover;
pub mod error;
pub mod file_history;
pub use githunk_core::fuzzy;
pub mod hunk_patch;
pub mod operations;
pub mod path_safety;
pub use githunk_logger::oplog;
pub mod reflog;
pub mod remote;
pub mod repository;
pub mod resource_limits;
pub mod rewrite;
pub mod status;
mod status_filter_cache;
pub mod watcher;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;

const REPO_CACHE_CAPACITY: usize = 4;

struct CachedRepoEntry {
    dir: PathBuf,
    dir_key: String,
    common_dir: PathBuf,
    common_dir_key: String,
    config_path: PathBuf,
    config_stamp: Option<(std::time::SystemTime, u64)>,
    repo: Arc<gix::ThreadSafeRepository>,
}

fn repo_cache() -> &'static Mutex<Vec<CachedRepoEntry>> {
    static CACHE: OnceLock<Mutex<Vec<CachedRepoEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::with_capacity(REPO_CACHE_CAPACITY)))
}

pub(crate) type FileStamp = (std::time::SystemTime, u64);

pub(crate) fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Evicts cached `gix::ThreadSafeRepository` handles matching `work_dir` or
/// `common_dir` when a repository tab is parked or closed so packfile mappings
/// and parsed config are released promptly.
pub fn evict_cached_repo(work_dir: &Path, common_dir: Option<&Path>) {
    #[cfg(test)]
    let _cache_read_guard = repo_cache_tests::acquire_shared_access();
    let work_key = githunk_util::path::normalize_path_key(work_dir);
    let common_key = common_dir.map(githunk_util::path::normalize_path_key);
    let mut entries = repo_cache().lock();
    entries.retain(|entry| {
        entry.dir != work_dir
            && entry.dir_key != work_key
            && common_dir.is_none_or(|cd| entry.common_dir != cd)
            && common_key
                .as_deref()
                .is_none_or(|cd| entry.common_dir_key != cd)
    });
    drop(entries);
    cli_runner::evict_restricted_cache(work_dir, common_dir);
    status::evict_filter_cache(common_dir);
}

/// Opens a `gix::Repository` via a shared process-wide `ThreadSafeRepository`
/// MRU cache so repeated diff, status, blame, and metadata reads reuse open
/// packfile handles and parsed configuration instead of re-opening `.git` from
/// scratch on every call. Automatically invalidates whenever `.git/config`
/// changes on disk.
pub(crate) fn open_repo_cached(dir: &Path) -> Result<gix::Repository, gix::Error> {
    #[cfg(test)]
    let _cache_read_guard = repo_cache_tests::acquire_shared_access();
    let cache = repo_cache();
    let key = dir.to_path_buf();
    let mut computed_dir_key: Option<String> = None;
    {
        let mut entries = cache.lock();
        let pos = entries.iter().position(|e| e.dir == key).or_else(|| {
            if entries.is_empty() {
                return None;
            }
            let norm = computed_dir_key
                .get_or_insert_with(|| githunk_util::path::normalize_path_key(dir))
                .as_str();
            entries.iter().position(|e| e.dir_key == norm)
        });
        if let Some(pos) = pos {
            let fresh = file_stamp(&entries[pos].config_path) == entries[pos].config_stamp;
            if fresh {
                let entry = entries.remove(pos);
                let repo = Arc::clone(&entry.repo);
                entries.push(entry);
                return Ok(repo.to_thread_local());
            }
            entries.remove(pos);
        }
    }
    let opened = Arc::new(gix::ThreadSafeRepository::open(dir)?);
    let local = opened.to_thread_local();
    let common_dir = local.common_dir().to_path_buf();
    let dir_key = computed_dir_key.unwrap_or_else(|| githunk_util::path::normalize_path_key(dir));
    let common_dir_key = githunk_util::path::normalize_path_key(&common_dir);
    let config_path = common_dir.join("config");
    let config_stamp = file_stamp(&config_path);
    {
        let mut entries = cache.lock();
        if let Some(pos) = entries
            .iter()
            .position(|e| e.dir == key || e.dir_key == dir_key)
        {
            entries.remove(pos);
        } else if entries.len() >= REPO_CACHE_CAPACITY {
            entries.remove(0);
        }
        entries.push(CachedRepoEntry {
            dir: key,
            dir_key,
            common_dir,
            common_dir_key,
            config_path,
            config_stamp,
            repo: opened,
        });
    }
    Ok(local)
}

/// Opens a `gix::Repository` for one-shot background scans (Activity, Pet)
/// without inserting into or evicting from the shared MRU cache. If the
/// repository is already cached and fresh (for example, the active tab), reuses
/// its open packfile handles read-only.
pub fn open_repo_uncached(dir: &Path) -> Result<gix::Repository, gix::Error> {
    {
        let entries = repo_cache().lock();
        let matched = entries.iter().find(|e| e.dir == dir).or_else(|| {
            if entries.is_empty() {
                return None;
            }
            let dir_key = githunk_util::path::normalize_path_key(dir);
            entries.iter().find(|e| e.dir_key == dir_key)
        });
        if let Some(entry) = matched
            && file_stamp(&entry.config_path) == entry.config_stamp
        {
            return Ok(entry.repo.to_thread_local());
        }
    }
    gix::open(dir)
}

/// Reads a raw Git object blob by OID from the cached repository handle,
/// enforcing `max_bytes` before allocating the full object payload.
pub fn load_blob_bytes(
    git_dir: &Path,
    oid: [u8; 20],
    max_bytes: u64,
) -> Result<Arc<Vec<u8>>, String> {
    let repo = open_repo_cached(git_dir).map_err(|e| e.to_string())?;
    let id = gix::ObjectId::from(oid);
    let header = repo.find_header(id).map_err(|e| e.to_string())?;
    let size = header.size();
    if size > max_bytes {
        return Err(format!(
            "blob size {size} bytes exceeds limit {max_bytes} bytes"
        ));
    }
    let mut object = repo.find_object(id).map_err(|e| e.to_string())?;
    Ok(Arc::new(std::mem::take(&mut object.data)))
}

/// Reads a raw Git blob addressed by a revspec (such as `<oid>:<path>`) from
/// the cached repository handle, checking object kind and `max_bytes` before
/// allocating the payload.
pub fn read_blob_bytes_by_spec(work_dir: &Path, spec: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let repo = open_repo_cached(work_dir).ok()?;
    let id = repo.rev_parse_single(spec).ok()?;
    let header = repo.find_header(id).ok()?;
    if header.kind() != gix::object::Kind::Blob || header.size() > max_bytes as u64 {
        return None;
    }
    let mut object = repo.find_object(id).ok()?;
    Some(std::mem::take(&mut object.data))
}

pub use bisect::{
    BisectMark, BisectStatus, bisect_mark, bisect_reset, bisect_start, bisect_status,
};
pub use blame::{BlameLine, FileBlame, load_file_blame, parse_line_porcelain};
pub use file_history::{FileHistoryEntry, load_file_history, load_line_history};
pub use hunk_patch::{
    ParsedPatch, PartialPatchMode, PatchHunk, PatchLine, PatchLineKind, PatchSelectionSide,
    build_hunk_patch, build_line_selection_patch, has_line_selection_changes,
    parse_single_file_patch,
};
pub use path_safety::{resolve_worktree_open_target, resolve_worktree_path};
pub use reflog::{ReflogEntry, load_reflog};
pub use resource_limits::{NofileHeadroom, ensure_file_descriptor_headroom};

pub use diff_tree::{
    ConflictStages, DiffError, DiffImageFormat, FileDiff, ImageDiff, ImageDiffSide,
    RepoFilePreview, RepoFilePreviewContent, SubmoduleDiff, diff_contents, load_commit_file_diff,
    load_commit_file_diffs, load_commit_pair_file_diff, load_commit_pair_file_diffs,
    load_commit_worktree_file_diff, load_commit_worktree_file_diffs, load_conflict_stages,
    load_file_diff, load_repo_file_content, load_repo_file_preview, load_staged_file_diff,
    load_submodule_conflict_diff, load_worktree_file_diffs,
};
pub use notify::Watcher as RepositoryWatcher;
pub use oplog::{OpLogEntry, OpLogKind};
pub use repository::{
    LocalRefsSnapshot, RemoteAndTagRefsSnapshot, RemoteInfo, RepoBadgeStatus, RepoOperationBadge,
    RepoSnapshot, SnapshotError, SnapshotRefreshTimings, StashInfo, WorktreeInfo, apply_local_refs,
    apply_remote_and_tag_refs, git_index_and_metadata_stamp, git_metadata_stamp, git_stamps,
    inspect_repo_badge_status, inspect_repo_badge_status_with_cli, load_local_refs,
    load_remote_and_tag_refs, load_snapshot, load_snapshot_fast, load_snapshot_head_only,
    load_snapshot_with_parents, load_snapshot_with_parents_with_timings,
    load_working_tree_snapshot, load_working_tree_snapshot_with_options, merge_working_tree_into,
    refresh_snapshot_scoped, refresh_snapshot_scoped_with_timings,
};
pub use rewrite::{
    RebaseAction, RebasePlanItem, Rewrite, RewriteError, abort_rebase, continue_rebase,
    execute_interactive_rebase, load_rebase_plan, rebase_in_progress, rewrite, skip_rebase,
};
pub use status::{ChangeKind, FileChange, list_changes, list_tracked_changes};
pub use watcher::{WatchEvent, WatchScope, spawn_watcher, spawn_watcher_with_callback};

pub use activity::{
    ActivityBranchScope, ActivityCommitDetail, ActivityCommitRecord, ActivityRepoEntry,
    ActivityRepoStatus, CommitLineStats, IncrementalHeaderScanOutcome, RangeAuthorInfo,
    RangeAuthorSummary, RawActivityAuthor, RepoActivityHeaderScan,
    compute_activity_refs_fingerprint, default_review_base_branch, is_ancestor_oid,
    load_activity_commits_summary, load_range_author_summary, merge_base_oid,
    read_configured_user_emails, resolve_activity_repositories, scan_repo_activity_headers,
    scan_repo_activity_headers_incremental, scan_repo_line_stats_for_oids,
    scan_repo_line_stats_since,
};
pub use cli_runner::{
    CliError, EphemeralHttpAuth, GitCli, ShellEnvironment, capture_login_shell_environment,
    fallback_shell_environment, init_process_spawner, is_http_auth_failure_stderr,
    is_https_remote_url,
};
pub use commit_actions::{
    CommitActionError, CommitPatchKind, branch_url_from_remote, commit_branch_name,
    commit_url_from_remote, commit_worktree_files, load_commit_patch, load_remote_url,
    remote_web_url, tag_url_from_remote,
};
pub use commit_store::{
    CommitHistory, CommitInfo, CommitPair, CommitRefs, CompactAuthor, CompactBody, CompactSubject,
    CompactTimestamp, HISTORY_FIRST_PAGE_SIZE, HISTORY_INITIAL_WINDOW, HistoryError,
    HistoryLoadTimings, HistoryVisibility, VisibilityTarget, head_oid, load_commit_body,
    load_commit_files, load_commit_pair_files, load_history, load_history_at_head_with_visibility,
    load_history_first_page_fast, load_history_for, load_history_page, load_history_page_at_head,
    load_history_page_for, load_history_page_with_visibility, load_history_with_visibility,
    matching_commit_indexes, matching_commit_indexes_with_options, next_history_window, oid_hex,
};
pub use context::{
    ContextError, RepoContext, RepoContextExt, RepoTargetKind, ResolvedRepoTarget,
    resolve_repository_target,
};
pub use discover::discover_workspace_repositories;
pub use error::ActivityError;
pub use fuzzy::{
    CompiledSearchQuery, ParsedFuzzyQuery, ParsedSubstringQuery, SearchOptions, fuzzy_match_ranges,
    fuzzy_match_score_and_ranges, fuzzy_matches, oid_prefix_match_range, search_match_ranges,
    substring_match_ranges,
};
pub use githunk_executor::{
    CancelOnDrop, CancellationToken, GithunkExecutor, GithunkExecutorMetrics, GithunkExecutorPool,
    LatestTaskSlot, MutationGate, MutationGateMetrics, diff_worker_threads, init_githunk_executor,
    interactive_worker_threads, repo_load_worker_threads,
};
pub use operations::{
    BatchPullOutcome, BatchPullStrategy, DEFAULT_BACKGROUND_FETCH_TIMEOUT,
    MAX_BACKGROUND_FETCH_TIMEOUT, PullMode, ResetMode, SubmoduleConflictResolution,
    WorktreeRemovalBlocker, abort_cherry_pick, abort_merge, abort_revert, add_remote,
    add_submodule, add_worktree, annotate_tag, apply_patch, batch_pull_repository,
    build_clone_args, checkout_branch, checkout_commit, checkout_remote_branch, checkout_tag,
    cherry_pick_commit, classify_worktree_removal_blocker, clone_repository,
    clone_repository_with_options, commit, commit_submodule, continue_cherry_pick, continue_merge,
    continue_revert, create_branch, create_tag, delete_branch, delete_remote_branch,
    delete_remote_tag, delete_tag, delete_worktree_file, discard_all_changes, discard_file_changes,
    discard_patch, discard_submodule_changes, edit_remote, error_mentions_git_lfs, fetch_all,
    fetch_all_background, fetch_all_background_with_timeout, fetch_remote, head_commit_message,
    ignore_pattern, ignore_patterns_for_path, infer_repo_name_from_url, init_repository,
    init_submodule, is_git_lfs_available, is_missing_git_lfs_error,
    is_pull_no_tracking_information, is_push_no_upstream_branch, is_push_rejected_non_fast_forward,
    is_push_upstream_branch_mismatch, list_repository_files, load_commit_template, merge_branch,
    pull, pull_branch, pull_from_remote_branch_and_track, pull_with_mode, push, push_branch,
    push_branch_force, push_force, push_tag, push_tag_force, push_to_remote_branch_and_track,
    rebase_onto, remove_remote, remove_submodule, remove_worktree, remove_worktree_force,
    rename_branch, repo_has_fetchable_submodules, repo_has_remotes, repo_is_missing_git_lfs,
    repo_uses_git_lfs, reset_branch_to_remote, reset_commit, resolve_head_hex, resolve_ref_hex,
    resolve_submodule_conflict, revert_commit, set_upstream, stage_all_changes, stage_directory,
    stage_file, stage_patch, stash_apply, stash_directory, stash_drop, stash_file, stash_pop,
    stash_push, tag_annotation, unstage_all_changes, unstage_directory, unstage_file,
    unstage_patch, update_submodule, write_resolved_file, write_worktree_file,
    write_worktree_file_bytes,
};

#[cfg(test)]
pub(crate) mod repo_cache_tests {
    use super::*;
    use std::process::Command;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "githunk-repo-cache-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos()
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            let status = Command::new("git")
                .arg("init")
                .arg("-q")
                .current_dir(&path)
                .status()
                .expect("git init");
            assert!(status.success());
            Self(path)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            evict_cached_repo(&self.0, None);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn is_cached(dir: &Path) -> bool {
        repo_cache().lock().iter().any(|entry| entry.dir == dir)
    }

    pub(crate) struct TestCacheLock;

    pub(crate) struct TestCacheGuard(Option<parking_lot::RwLockWriteGuard<'static, ()>>);

    impl Drop for TestCacheGuard {
        fn drop(&mut self) {
            CACHE_ISOLATION_OWNER.with(|owner| owner.set(false));
            self.0.take();
        }
    }

    impl TestCacheLock {
        pub(crate) fn lock(&self) -> TestCacheGuard {
            let guard = cache_rw_lock().write();
            CACHE_ISOLATION_OWNER.with(|owner| owner.set(true));
            TestCacheGuard(Some(guard))
        }
    }

    std::thread_local! {
        static CACHE_ISOLATION_OWNER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn cache_rw_lock() -> &'static parking_lot::RwLock<()> {
        static RW: OnceLock<parking_lot::RwLock<()>> = OnceLock::new();
        RW.get_or_init(|| parking_lot::RwLock::new(()))
    }

    pub(super) fn acquire_shared_access() -> Option<parking_lot::RwLockReadGuard<'static, ()>> {
        if CACHE_ISOLATION_OWNER.with(std::cell::Cell::get) {
            None
        } else {
            Some(cache_rw_lock().read())
        }
    }

    pub(crate) fn test_lock() -> &'static TestCacheLock {
        static LOCK: TestCacheLock = TestCacheLock;
        &LOCK
    }

    #[test]
    fn repo_cache_caps_at_4_mru_entries_and_evicts_by_work_or_common_dir() {
        let _guard = test_lock().lock();
        let repos: Vec<_> = (0..5)
            .map(|idx| TempDirGuard::new(&format!("r{idx}")))
            .collect();
        for repo in &repos {
            open_repo_cached(&repo.0).expect("open cached repo");
        }
        assert!(
            !is_cached(&repos[0].0),
            "opening 5th repo should evict LRU 1st repo under capacity 4"
        );
        let r4_common = repos[4].0.join(".git");
        let cached_r4_common = repo_cache()
            .lock()
            .iter()
            .find(|entry| entry.dir == repos[4].0)
            .map(|entry| entry.common_dir.clone())
            .expect("r4 cached");
        evict_cached_repo(Path::new("/nonexistent"), Some(&cached_r4_common));
        assert!(!is_cached(&repos[4].0));
        let _ = r4_common;
    }

    #[test]
    fn open_repo_uncached_does_not_pollute_cache_and_reuses_existing_entries() {
        let _guard = test_lock().lock();
        let active: Vec<_> = (0..4)
            .map(|idx| TempDirGuard::new(&format!("uncached-active-{idx}")))
            .collect();
        let bg = TempDirGuard::new("uncached-bg");

        for repo in &active {
            open_repo_cached(&repo.0).expect("cache active repo");
        }
        for repo in &active {
            assert!(is_cached(&repo.0));
        }

        open_repo_uncached(&bg.0).expect("open bg uncached");
        assert!(
            !is_cached(&bg.0),
            "uncached scan must not insert into MRU cache"
        );
        for repo in &active {
            assert!(
                is_cached(&repo.0),
                "uncached scan must not evict cached active repo"
            );
        }

        open_repo_uncached(&active[0].0).expect("reuse active repo via uncached helper");
        assert!(is_cached(&active[0].0));
    }
}
