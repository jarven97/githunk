use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_backend::{AsyncRepoReadService, AsyncRepoWriteService, BackendError, BoxFuture};
use githunk_core::{
    ChangeKind, CommitHistory, CommitPair, FileChange, FileDiff, HistoryVisibility,
    LocalRefsSnapshot, RemoteAndTagRefsSnapshot, RepoBadgeStatus, RepoContext, RepoFilePreview,
    RepoFilePreviewContent, RepoSnapshot, ResolvedRepoTarget, SnapshotRefreshTimings, WatchScope,
    oid_hex, sidebar_fingerprint,
};
use githunk_plugin_forge_api::{AtomicCommitRequest, ForgeTreeEntryKind};

use super::diff::{build_blob_file_diff, build_file_diff, compare_file_to_change};
use super::{ForgeVirtualBackendService, map_forge_err, parse_sha_or_zero};

impl ForgeVirtualBackendService {
    async fn load_compare_file_diffs(
        &self,
        base_oid: [u8; 20],
        head_oid: [u8; 20],
        requested: &[FileChange],
    ) -> Result<Vec<FileDiff>, BackendError> {
        let base_hex = oid_hex(&base_oid);
        let head_hex = oid_hex(&head_oid);
        let files = self.compare_oids_cached(base_oid, head_oid).await?;
        let mut out = Vec::new();
        for file in files.iter().filter(|file| {
            requested.is_empty()
                || requested.iter().any(|change| {
                    githunk_util::path::to_posix_path_string(&change.path) == file.path
                })
        }) {
            if let Some(cached) = self.cache.get_file_diff(&base_hex, &head_hex, &file.path) {
                out.push((*cached).clone());
                continue;
            }

            let path_buf = PathBuf::from(&file.path);
            let old_path_buf = file.previous_path.as_ref().map(PathBuf::from);
            // Multi-file batches reuse inline compare patches directly to avoid
            // issuing 2 serial blob HTTP requests per file.
            let diff = if requested.len() > 1
                && let Some(patch) = file.patch.as_deref()
            {
                build_file_diff(
                    path_buf,
                    old_path_buf,
                    Some(file.status.as_str()),
                    patch,
                    file.additions,
                    file.deletions,
                )
            } else {
                let status_lower = file.status.to_ascii_lowercase();
                let is_added = matches!(status_lower.as_str(), "added" | "new");
                let is_deleted = matches!(status_lower.as_str(), "removed" | "deleted");
                let old_path_str = file.previous_path.as_deref().unwrap_or(&file.path);

                let before = if is_added {
                    Ok(None)
                } else {
                    self.fetch_blob_for_oid_cached(Some(base_oid), &base_hex, old_path_str)
                        .await
                        .map(Some)
                };
                let after = if is_deleted {
                    Ok(None)
                } else {
                    self.fetch_blob_for_oid_cached(Some(head_oid), &head_hex, &file.path)
                        .await
                        .map(Some)
                };

                match (before, after) {
                    (Ok(before_text), Ok(after_text)) => build_blob_file_diff(
                        path_buf.clone(),
                        old_path_buf.clone(),
                        before_text.as_deref().map(str::as_bytes),
                        after_text.as_deref().map(str::as_bytes),
                    )
                    .unwrap_or_else(|| {
                        build_file_diff(
                            path_buf,
                            old_path_buf,
                            Some(file.status.as_str()),
                            file.patch.as_deref().unwrap_or(""),
                            file.additions,
                            file.deletions,
                        )
                    }),
                    _ => build_file_diff(
                        path_buf,
                        old_path_buf,
                        Some(file.status.as_str()),
                        file.patch.as_deref().unwrap_or(""),
                        file.additions,
                        file.deletions,
                    ),
                }
            };

            self.cache.put_file_diff(
                base_hex.clone(),
                head_hex.clone(),
                file.path.clone(),
                diff.clone(),
            );
            out.push(diff);
        }
        Ok(out)
    }
}

impl AsyncRepoReadService for ForgeVirtualBackendService {
    fn try_resolve_repository_target_sync(
        &self,
        _path: &Path,
    ) -> Option<Result<ResolvedRepoTarget, BackendError>> {
        Some(Ok(self.resolved_target()))
    }

    fn resolve_repository_target(
        &self,
        _path: PathBuf,
    ) -> BoxFuture<'_, Result<ResolvedRepoTarget, BackendError>> {
        let target = self.resolved_target();
        Box::pin(async move { Ok(target) })
    }

    fn open_repo_context(
        &self,
        _path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoContext, BackendError>> {
        let ctx = self.repo_context();
        Box::pin(async move { Ok(ctx) })
    }

    fn load_snapshot_head_only(
        &self,
        _path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        Box::pin(async move {
            let branches = self.branches_cache.borrow().clone();
            let tags = self.tags_cache.borrow().clone();
            Ok(self.build_snapshot(&branches, &tags))
        })
    }

    fn load_local_refs(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<LocalRefsSnapshot, BackendError>> {
        Box::pin(async move {
            let branches = self
                .provider
                .list_branches(&self.repo)
                .await
                .map_err(map_forge_err)?;
            *self.branches_cache.borrow_mut() = branches.clone();

            let mut names = Vec::with_capacity(branches.len());
            let mut tips = Vec::with_capacity(branches.len());
            let mut upstreams = Vec::with_capacity(branches.len());
            for branch in &branches {
                let name: Arc<str> = Arc::from(branch.name.as_str());
                let remote: Arc<str> = Arc::from(format!("origin/{}", branch.name));
                names.push(Arc::clone(&name));
                tips.push((Arc::clone(&name), parse_sha_or_zero(&branch.commit_sha)));
                upstreams.push((name, remote));
            }
            Ok(LocalRefsSnapshot {
                branches: names,
                branch_tips: tips,
                branch_tip_times: Vec::new(),
                branch_upstreams: upstreams,
            })
        })
    }

    fn load_remote_and_tag_refs(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<RemoteAndTagRefsSnapshot, BackendError>> {
        Box::pin(async move {
            let branches = {
                let cached = self.branches_cache.borrow().clone();
                if cached.is_empty() {
                    let fetched = self
                        .provider
                        .list_branches(&self.repo)
                        .await
                        .map_err(map_forge_err)?;
                    *self.branches_cache.borrow_mut() = fetched.clone();
                    fetched
                } else {
                    cached
                }
            };
            let tags = self
                .provider
                .list_tags(&self.repo)
                .await
                .unwrap_or_default();
            *self.tags_cache.borrow_mut() = tags.clone();

            let extra_remotes = self.extra_remotes.borrow();
            let extra_count: usize = extra_remotes.iter().map(|r| r.branches.len()).sum();
            let mut remote_branches = Vec::with_capacity(branches.len() + extra_count);
            let mut remote_branch_tips = Vec::with_capacity(branches.len() + extra_count);
            for branch in &branches {
                let name: Arc<str> = Arc::from(format!("origin/{}", branch.name));
                remote_branches.push(Arc::clone(&name));
                remote_branch_tips.push((name, parse_sha_or_zero(&branch.commit_sha)));
            }
            for remote in extra_remotes.iter() {
                for branch in &remote.branches {
                    let name: Arc<str> = Arc::from(format!("{}/{}", remote.name, branch.name));
                    remote_branches.push(Arc::clone(&name));
                    remote_branch_tips.push((name, parse_sha_or_zero(&branch.commit_sha)));
                }
            }
            drop(extra_remotes);

            let mut tag_names = Vec::with_capacity(tags.len());
            let mut tag_tips = Vec::with_capacity(tags.len());
            for tag in &tags {
                let name: Arc<str> = Arc::from(tag.name.as_str());
                tag_names.push(Arc::clone(&name));
                tag_tips.push((name, parse_sha_or_zero(&tag.commit_sha)));
            }

            Ok(RemoteAndTagRefsSnapshot {
                remote_branches,
                remote_branch_tips,
                remote_branch_tip_times: Vec::new(),
                tags: tag_names,
                tag_tips,
            })
        })
    }

    fn load_working_tree_snapshot(
        &self,
        mut snapshot: RepoSnapshot,
        _scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        Box::pin(async move {
            snapshot.changes = self.overlay_file_changes();
            snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
            Ok(snapshot)
        })
    }

    fn load_snapshot_with_parents(
        &self,
        _path: PathBuf,
        _parent_stack: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        Box::pin(async move {
            let branches = self
                .provider
                .list_branches(&self.repo)
                .await
                .map_err(map_forge_err)?;
            *self.branches_cache.borrow_mut() = branches.clone();

            let tags = self
                .provider
                .list_tags(&self.repo)
                .await
                .unwrap_or_default();
            *self.tags_cache.borrow_mut() = tags.clone();

            self.refresh_extra_remotes().await;

            let snapshot = self.build_snapshot(&branches, &tags);
            Ok((
                snapshot,
                SnapshotRefreshTimings {
                    full_reload: true,
                    ..SnapshotRefreshTimings::default()
                },
            ))
        })
    }

    fn refresh_snapshot_scoped(
        &self,
        _previous: RepoSnapshot,
        _scope: WatchScope,
        _scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        self.load_snapshot_with_parents(self.virtual_root.clone(), Vec::new())
    }

    fn load_history_first_page_fast(
        &self,
        _context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        Box::pin(async move {
            self.load_history_inner(Some(head), limit, &visibility)
                .await
        })
    }

    fn load_history_page_with_visibility(
        &self,
        _context: RepoContext,
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        Box::pin(async move { self.load_history_inner(None, limit, &visibility).await })
    }

    fn load_history_with_visibility(
        &self,
        _context: RepoContext,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        Box::pin(async move {
            self.load_history_inner(None, super::FORGE_HISTORY_MAX_UNBOUNDED_LIMIT, &visibility)
                .await
        })
    }

    fn load_history_at_head_with_visibility(
        &self,
        _context: RepoContext,
        head: [u8; 20],
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        Box::pin(async move {
            self.load_history_inner(
                Some(head),
                super::FORGE_HISTORY_MAX_UNBOUNDED_LIMIT,
                &visibility,
            )
            .await
        })
    }

    fn load_history_page_at_head(
        &self,
        _context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        Box::pin(async move {
            self.load_history_inner(Some(head), limit, &visibility)
                .await
        })
    }

    fn load_commit_files(
        &self,
        _context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        Box::pin(async move {
            let Some(parent_oid) = self.resolve_parent_oid(oid).await else {
                return Ok(Vec::new());
            };
            let files = self.compare_oids_cached(parent_oid, oid).await?;
            Ok(files.iter().map(compare_file_to_change).collect())
        })
    }

    fn load_commit_pair_files(
        &self,
        _context: RepoContext,
        pair: CommitPair,
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        Box::pin(async move {
            let files = self.compare_oids_cached(pair.base, pair.target).await?;
            Ok(files.iter().map(compare_file_to_change).collect())
        })
    }

    fn load_worktree_file_diffs(
        &self,
        _context: RepoContext,
        changes: Vec<FileChange>,
        staged: bool,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        Box::pin(async move {
            let overlay = self.overlay.borrow();
            let mut out = Vec::with_capacity(changes.len());
            for change in changes {
                let path_str = githunk_util::path::to_posix_path_string(&change.path);
                let diff = if staged {
                    overlay.diff_staged_file(&path_str)
                } else {
                    overlay.diff_working_file(&path_str)
                };
                if let Some(diff) = diff {
                    let status_str = match if staged {
                        change.staged
                    } else {
                        change.unstaged
                    } {
                        Some(ChangeKind::Added) => Some("added"),
                        Some(ChangeKind::Deleted) => Some("deleted"),
                        _ => Some("modified"),
                    };
                    out.push(build_file_diff(
                        change.path,
                        change.old_path,
                        status_str,
                        &diff.patch,
                        diff.added,
                        diff.removed,
                    ));
                }
            }
            Ok(out)
        })
    }

    fn load_commit_file_diffs(
        &self,
        _context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        Box::pin(async move {
            let Some(parent_oid) = self.resolve_parent_oid(oid).await else {
                return Ok(Vec::new());
            };
            self.load_compare_file_diffs(parent_oid, oid, &changes)
                .await
        })
    }

    fn load_commit_pair_file_diffs(
        &self,
        _context: RepoContext,
        pair: CommitPair,
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        Box::pin(async move {
            self.load_compare_file_diffs(pair.base, pair.target, &changes)
                .await
        })
    }

    fn list_repository_files(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<Vec<PathBuf>, BackendError>> {
        Box::pin(async move {
            let sha = self.overlay.borrow().base_commit_sha.clone();
            if sha.is_empty() {
                return Ok(Vec::new());
            }
            let entries = if let Some(cached) = self.cache.get_tree(&sha) {
                (*cached).clone()
            } else {
                let fetched = self
                    .provider
                    .get_tree(&self.repo, &sha)
                    .await
                    .map_err(map_forge_err)?;
                self.cache.put_tree(sha, fetched.clone());
                fetched
            };
            let mut paths: Vec<PathBuf> = entries
                .into_iter()
                .filter(|entry| entry.kind == ForgeTreeEntryKind::Blob)
                .map(|entry| PathBuf::from(entry.path))
                .collect();
            paths.sort();
            Ok(paths)
        })
    }

    fn load_repo_file_content(
        &self,
        _context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoFilePreview, BackendError>> {
        Box::pin(async move {
            let path_str = githunk_util::path::to_posix_path_string(&path);
            let (overlay_hit, sha) = {
                let overlay = self.overlay.borrow();
                (
                    overlay
                        .overlay_content(&path_str)
                        .map(|opt| opt.map(str::to_owned)),
                    overlay.base_commit_sha.clone(),
                )
            };

            let text = match overlay_hit {
                Some(Some(content)) => content,
                Some(None) => {
                    return Ok(RepoFilePreview {
                        path,
                        size_bytes: 0,
                        content: RepoFilePreviewContent::Missing,
                        encoding: githunk_core::TextEncoding::Utf8,
                        raw_bytes: None,
                    });
                }
                None => {
                    if let Some(cached) = self.cache.get_blob(&sha, &path_str) {
                        (*cached).clone()
                    } else {
                        let fetched = self
                            .provider
                            .get_blob(&self.repo, &path_str, &sha)
                            .await
                            .map_err(map_forge_err)?;
                        self.cache.put_blob(sha, path_str.clone(), fetched.clone());
                        fetched
                    }
                }
            };

            let size_bytes = text.len() as u64;
            let line_count = text.lines().count();
            let is_markdown = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
                });
            Ok(RepoFilePreview {
                path,
                size_bytes,
                content: RepoFilePreviewContent::Text {
                    text: Arc::new(text),
                    line_count,
                    is_markdown,
                },
                encoding: githunk_core::TextEncoding::Utf8,
                raw_bytes: None,
            })
        })
    }

    fn resolve_head_hex(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let sha = self.overlay.borrow().base_commit_sha.clone();
        Box::pin(async move { Ok((!sha.is_empty()).then_some(sha)) })
    }

    fn repo_has_remotes(&self, _context: RepoContext) -> BoxFuture<'_, Result<bool, BackendError>> {
        Box::pin(async { Ok(true) })
    }

    fn evict_repo_cache(&self, _worktree: &Path, _common_dir: Option<&Path>) {
        self.clear_repo_caches();
    }

    fn inspect_repo_badge_status(
        &self,
        _path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoBadgeStatus, BackendError>> {
        let base_branch = self.overlay.borrow().base_branch.clone();
        let changes = self.overlay_file_changes();
        let staged = changes.iter().filter(|c| c.staged.is_some()).count();
        let unstaged = changes.iter().filter(|c| c.unstaged.is_some()).count();
        Box::pin(async move {
            Ok(RepoBadgeStatus {
                missing: false,
                branch: (!base_branch.is_empty()).then_some(base_branch),
                has_upstream: true,
                staged,
                unstaged,
                ..RepoBadgeStatus::default()
            })
        })
    }
}

impl AsyncRepoWriteService for ForgeVirtualBackendService {
    fn stage_file(
        &self,
        _context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.overlay
            .borrow_mut()
            .stage_file(&githunk_util::path::to_posix_path_string(&path));
        Box::pin(async { Ok(()) })
    }

    fn stage_all_changes(&self, _context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.overlay.borrow_mut().stage_all();
        Box::pin(async { Ok(()) })
    }

    fn unstage_file(
        &self,
        _context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.overlay
            .borrow_mut()
            .unstage_file(&githunk_util::path::to_posix_path_string(&path));
        Box::pin(async { Ok(()) })
    }

    fn unstage_all_changes(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let mut overlay = self.overlay.borrow_mut();
        let staged = std::mem::take(&mut overlay.staged);
        overlay.working.extend(staged);
        Box::pin(async { Ok(()) })
    }

    fn discard_file_changes(
        &self,
        _context: RepoContext,
        path: PathBuf,
        _is_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.overlay
            .borrow_mut()
            .discard_working(&githunk_util::path::to_posix_path_string(&path));
        Box::pin(async { Ok(()) })
    }

    fn discard_all_changes(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.overlay.borrow_mut().discard_all();
        Box::pin(async { Ok(()) })
    }

    fn commit(
        &self,
        _context: RepoContext,
        message: String,
        _no_verify: bool,
        _amend: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        Box::pin(async move {
            if message.trim().is_empty() {
                return Err(BackendError::Io("commit message cannot be empty".into()));
            }
            let (branch, expected_parent_sha, actions) = {
                let overlay = self.overlay.borrow();
                (
                    overlay.base_branch.clone(),
                    overlay.base_commit_sha.clone(),
                    overlay.staged_atomic_actions(),
                )
            };
            if actions.is_empty() {
                return Err(BackendError::Io("no staged changes to commit".into()));
            }
            let result = self
                .provider
                .commit_files_atomic(
                    &self.repo,
                    AtomicCommitRequest {
                        branch,
                        expected_parent_sha,
                        message,
                        actions,
                    },
                )
                .await
                .map_err(map_forge_err)?;

            let mut overlay = self.overlay.borrow_mut();
            let new_sha = result.commit_sha;
            for (path, change) in &overlay.staged {
                if let Some(text) = change.new_text() {
                    self.cache
                        .put_blob(new_sha.clone(), path.clone(), text.to_owned());
                }
            }
            overlay.base_commit_sha = new_sha;
            overlay.staged.clear();
            self.invalidate_history_caches();
            Ok(())
        })
    }

    fn checkout_branch(
        &self,
        _context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        Box::pin(async move {
            if self.overlay.borrow().is_dirty() {
                return Err(BackendError::Io(
                    "virtual workspace has uncommitted edits; commit or discard before switching branches"
                        .into(),
                ));
            }
            let branches = self
                .provider
                .list_branches(&self.repo)
                .await
                .map_err(map_forge_err)?;
            *self.branches_cache.borrow_mut() = branches.clone();
            let target = branches
                .into_iter()
                .find(|b| b.name == branch)
                .ok_or_else(|| BackendError::Io(format!("branch '{branch}' not found")))?;
            let mut overlay = self.overlay.borrow_mut();
            overlay.base_branch = target.name;
            overlay.base_commit_sha = target.commit_sha;
            Ok(())
        })
    }

    fn fetch_all(&self, _context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        Box::pin(async move { self.fetch_all_inner().await })
    }

    fn fetch_all_background(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        Box::pin(async move { self.fetch_all_inner().await })
    }

    fn fetch_remote(
        &self,
        _context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        Box::pin(async move { self.fetch_remote_inner(&name).await })
    }

    fn add_remote(
        &self,
        _context: RepoContext,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        Box::pin(async move { self.add_remote_inner(name, fetch_url, push_url).await })
    }

    fn edit_remote(
        &self,
        _context: RepoContext,
        current_name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        Box::pin(async move {
            self.edit_remote_inner(current_name, new_name, fetch_url, push_url)
                .await
        })
    }

    fn remove_remote(
        &self,
        _context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        Box::pin(async move { self.remove_remote_inner(name) })
    }
}
