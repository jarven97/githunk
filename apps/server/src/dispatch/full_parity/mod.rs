mod extended;

use std::path::{Path, PathBuf};

use githunk_core::{
    BatchPullStrategy, BisectMark, CommitPair, CommitPatchKind, FileChange, RebasePlanItem,
    RepoContext, RepoSnapshot, Rewrite, SubmoduleConflictResolution, WatchScope,
};
use githunk_git_core::RepoContextExt;
use githunk_plugin_remote_proto::convert::pull_mode_from_wire;
use githunk_plugin_remote_proto::{
    RpcError, RpcErrorCode, RpcRequest, RpcResponse, decode_payload, encode_payload,
    validate_repo_relative_path,
};
use githunk_plugin_review_ledger::{
    BranchReviewBookmark, ReviewQuery, ReviewRecord, ReviewRecordSource, ReviewTarget,
};

use super::ServerState;
use super::validation::{map_path_error, validate_ref_arg};

pub(super) fn encode_bytes<T: serde::Serialize>(val: &T) -> Result<RpcResponse, RpcError> {
    encode_payload(val).map(RpcResponse::Bytes).map_err(|e| {
        RpcError::new(
            RpcErrorCode::Internal,
            format!("encode payload failed: {e}"),
        )
    })
}

pub(super) fn decode_bytes<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    label: &str,
) -> Result<T, RpcError> {
    decode_payload(bytes).map_err(|e| {
        RpcError::new(
            RpcErrorCode::InvalidRequest,
            format!("decode {label} failed: {e}"),
        )
    })
}

pub(super) fn encode_json<T: serde::Serialize>(val: &T) -> Result<RpcResponse, RpcError> {
    serde_json::to_string(val)
        .map(RpcResponse::Text)
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("encode json failed: {e}")))
}

pub(super) fn decode_json<T: serde::de::DeserializeOwned>(
    raw: &str,
    label: &str,
) -> Result<T, RpcError> {
    serde_json::from_str(raw).map_err(|e| {
        RpcError::new(
            RpcErrorCode::InvalidRequest,
            format!("decode {label} json failed: {e}"),
        )
    })
}

pub(super) fn git_err(err: impl std::fmt::Display) -> RpcError {
    RpcError::new(RpcErrorCode::GitError, err.to_string())
}

pub(super) fn validate_server_remote_url(url: &str, require_network: bool) -> Result<(), RpcError> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            "invalid remote repository URL",
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    let is_network_scheme = lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("ssh://")
        || lower.starts_with("git://");
    let is_scp_style = !trimmed.contains("://")
        && !trimmed.contains("::")
        && !trimmed.starts_with('/')
        && !trimmed.starts_with('\\')
        && !trimmed.starts_with('.')
        && trimmed.split_once(':').is_some_and(|(host, path)| {
            !host.is_empty()
                && !host.contains('/')
                && !host.contains('\\')
                && !path.is_empty()
                && !path.contains("://")
        });
    if require_network && !is_network_scheme && !is_scp_style {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            "only network remote URLs are allowed when scoped to --root",
        ));
    }
    if !is_network_scheme && trimmed.contains("::") {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            "unsupported remote transport helper in URL",
        ));
    }
    Ok(())
}

pub(super) fn validate_review_record_id(id: &str) -> Result<(), RpcError> {
    if id.is_empty() || id.contains(['/', '\\', '\0']) || id.contains("..") {
        return Err(RpcError::new(
            RpcErrorCode::InvalidPath,
            "invalid review record identifier",
        ));
    }
    Ok(())
}

pub(super) fn io_err(err: impl std::fmt::Display) -> RpcError {
    RpcError::new(RpcErrorCode::Internal, err.to_string())
}

impl ServerState {
    /// Validates a target path that may not exist yet (e.g. `clone`, `init`,
    /// `worktree add`) by verifying its nearest existing ancestor against
    /// `allowed_root` and rejecting `..` traversal components.
    pub(super) fn validate_new_target_path(&self, raw: &str) -> Result<PathBuf, RpcError> {
        githunk_plugin_remote_proto::validate_root_path(raw).map_err(map_path_error)?;
        let path = PathBuf::from(raw);
        for comp in path.components() {
            if matches!(comp, std::path::Component::ParentDir) {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidPath,
                    "parent directory traversal is not allowed",
                ));
            }
        }
        if std::fs::symlink_metadata(&path).is_ok() {
            return self.canonicalize_allowed_path(&path);
        }
        // Walk up to the nearest existing entry (including dangling symlinks)
        // and ensure it resolves inside allowed_root.
        let mut cursor = path.as_path();
        let mut suffix_parts = Vec::new();
        while std::fs::symlink_metadata(cursor).is_err() {
            let Some(name) = cursor.file_name() else {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidPath,
                    format!("cannot resolve ancestor for {}", path.display()),
                ));
            };
            suffix_parts.push(name.to_os_string());
            let Some(parent) = cursor.parent() else {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidPath,
                    format!("cannot resolve ancestor for {}", path.display()),
                ));
            };
            cursor = parent;
        }
        let mut resolved = self.canonicalize_allowed_path(cursor)?;
        for part in suffix_parts.into_iter().rev() {
            resolved.push(part);
        }
        Ok(resolved)
    }

    pub(super) fn validate_snapshot_context(
        &self,
        snapshot: &mut RepoSnapshot,
    ) -> Result<(), RpcError> {
        let work_dir = self.canonicalize_allowed_path(&snapshot.context.work_dir)?;
        let git_dir = self.canonicalize_allowed_path(&snapshot.context.git_dir)?;
        let common_dir = self.canonicalize_allowed_path(&snapshot.context.common_dir)?;
        let mut parent_stack = Vec::with_capacity(snapshot.context.parent_stack.len());
        for parent in &snapshot.context.parent_stack {
            parent_stack.push(self.canonicalize_allowed_path(parent)?);
        }
        snapshot.context = RepoContext {
            work_dir,
            git_dir,
            common_dir,
            parent_stack,
        };
        Ok(())
    }

    pub(super) fn dispatch_full_parity(
        &self,
        request: RpcRequest,
    ) -> Result<RpcResponse, RpcError> {
        match request {
            // --- Full snapshot, discovery, and stamp parity ---
            RpcRequest::DiscoverWorkspaceRepos { root } => {
                let canonical = self.validate_and_canonicalize_dir(&root)?;
                let repos = githunk_git_core::discover_workspace_repositories(&canonical);
                let mut allowed = Vec::with_capacity(repos.len());
                for repo in repos {
                    if let Ok(p) = self.canonicalize_allowed_path(&repo) {
                        allowed.push(p.to_string_lossy().into_owned());
                    }
                }
                Ok(RpcResponse::Paths(allowed))
            }
            RpcRequest::ResolveRepoTarget { path } => {
                let canonical = self.validate_and_canonicalize_dir(&path)?;
                let resolved = githunk_git_core::resolve_repository_target(&canonical)
                    .map_err(|e| RpcError::new(RpcErrorCode::NotFound, e.to_string()))?;
                // Verify resolved root & common dir remain inside allowed_root.
                let _ = self.canonicalize_allowed_path(&resolved.root_work_dir)?;
                let _ = self.canonicalize_allowed_path(&resolved.common_dir)?;
                encode_bytes(&resolved)
            }
            RpcRequest::LoadSnapshotHeadOnly { path } => {
                let ctx = self.resolve_allowed_repo(&path)?;
                let snapshot =
                    githunk_git_core::load_snapshot_head_only(&ctx.work_dir).map_err(git_err)?;
                encode_bytes(&snapshot)
            }
            RpcRequest::LoadLocalRefs { context } => {
                let ctx = self.validate_wire_context(&context)?;
                let refs = githunk_git_core::load_local_refs(&ctx, &self.cli).map_err(git_err)?;
                encode_bytes(&refs)
            }
            RpcRequest::LoadRemoteAndTagRefs { context } => {
                let ctx = self.validate_wire_context(&context)?;
                let refs =
                    githunk_git_core::load_remote_and_tag_refs(&ctx, &self.cli).map_err(git_err)?;
                encode_bytes(&refs)
            }
            RpcRequest::LoadWorkingTreeSnapshot {
                snapshot_bytes,
                scan_other_worktrees,
            } => {
                let mut snapshot: RepoSnapshot = decode_bytes(&snapshot_bytes, "snapshot")?;
                self.validate_snapshot_context(&mut snapshot)?;
                let updated = githunk_git_core::load_working_tree_snapshot_with_options(
                    snapshot,
                    &self.cli,
                    scan_other_worktrees,
                )
                .map_err(git_err)?;
                encode_bytes(&updated)
            }
            RpcRequest::LoadSnapshotWithParents { path, parent_stack } => {
                let ctx = self.resolve_allowed_repo(&path)?;
                let mut parents = Vec::with_capacity(parent_stack.len());
                for p in &parent_stack {
                    parents.push(self.validate_and_canonicalize_dir(p)?);
                }
                let result = githunk_git_core::load_snapshot_with_parents_with_timings(
                    &ctx.work_dir,
                    parents,
                    &self.cli,
                )
                .map_err(git_err)?;
                encode_bytes(&result)
            }
            RpcRequest::RefreshSnapshotScoped {
                previous_bytes,
                scope_bits,
                scan_other_worktrees,
            } => {
                let mut previous: RepoSnapshot =
                    decode_bytes(&previous_bytes, "previous_snapshot")?;
                self.validate_snapshot_context(&mut previous)?;
                let scope = WatchScope::from_bits_truncate(scope_bits);
                let result = githunk_git_core::refresh_snapshot_scoped_with_timings(
                    &previous,
                    scope,
                    scan_other_worktrees,
                    &self.cli,
                )
                .map_err(git_err)?;
                encode_bytes(&result)
            }
            RpcRequest::GitMetadataStamp { context } => {
                let ctx = self.validate_wire_context(&context)?;
                Ok(RpcResponse::OptionalU64(
                    githunk_git_core::git_metadata_stamp(&ctx),
                ))
            }
            RpcRequest::GitIndexAndMetadataStamp { context } => {
                let ctx = self.validate_wire_context(&context)?;
                Ok(RpcResponse::OptionalU64(
                    githunk_git_core::git_index_and_metadata_stamp(&ctx),
                ))
            }
            RpcRequest::InspectRepoBadgeStatus { path } => {
                let canonical = self.validate_and_canonicalize_dir(&path)?;
                let status =
                    githunk_git_core::inspect_repo_badge_status_with_cli(&canonical, &self.cli);
                encode_bytes(&status)
            }

            // --- Rich diffs, file tree, and auxiliary reads ---
            RpcRequest::CommitWorktreeFiles { context, oid } => {
                let ctx = self.validate_wire_context(&context)?;
                let files = githunk_git_core::commit_worktree_files(&ctx, &self.cli, oid)
                    .map_err(git_err)?;
                encode_bytes(&files)
            }
            RpcRequest::LoadCommitPatch {
                context,
                oid,
                kind_bytes,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let kind: CommitPatchKind = decode_bytes(&kind_bytes, "CommitPatchKind")?;
                let patch = githunk_git_core::load_commit_patch(&ctx, &self.cli, oid, kind)
                    .map_err(git_err)?;
                Ok(RpcResponse::Text(patch))
            }
            RpcRequest::LoadCommitBody { context, oid } => {
                let ctx = self.validate_wire_context(&context)?;
                Ok(RpcResponse::OptionalText(
                    githunk_git_core::load_commit_body(&ctx, oid),
                ))
            }
            RpcRequest::LoadWorktreeFileDiffs {
                context,
                changes_bytes,
                staged,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let changes: Vec<FileChange> = decode_bytes(&changes_bytes, "FileChange list")?;
                if changes.len() > super::MAX_BATCH_DIFF_TARGETS {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        format!(
                            "batch diff target count {} exceeds limit {}",
                            changes.len(),
                            super::MAX_BATCH_DIFF_TARGETS
                        ),
                    ));
                }
                let diffs = githunk_git_core::load_worktree_file_diffs(&ctx, &changes, staged)
                    .map_err(git_err)?;
                encode_bytes(&diffs)
            }
            RpcRequest::LoadCommitFileDiffs {
                context,
                oid,
                changes_bytes,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let changes: Vec<FileChange> = decode_bytes(&changes_bytes, "FileChange list")?;
                if changes.len() > super::MAX_BATCH_DIFF_TARGETS {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        format!(
                            "batch diff target count {} exceeds limit {}",
                            changes.len(),
                            super::MAX_BATCH_DIFF_TARGETS
                        ),
                    ));
                }
                let diffs = githunk_git_core::load_commit_file_diffs(&ctx, &oid, &changes)
                    .map_err(git_err)?;
                encode_bytes(&diffs)
            }
            RpcRequest::LoadCommitPairFileDiffs {
                context,
                base_oid,
                target_oid,
                changes_bytes,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let changes: Vec<FileChange> = decode_bytes(&changes_bytes, "FileChange list")?;
                if changes.len() > super::MAX_BATCH_DIFF_TARGETS {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        format!(
                            "batch diff target count {} exceeds limit {}",
                            changes.len(),
                            super::MAX_BATCH_DIFF_TARGETS
                        ),
                    ));
                }
                let pair = CommitPair::new(base_oid, target_oid);
                let diffs = githunk_git_core::load_commit_pair_file_diffs(&ctx, pair, &changes)
                    .map_err(git_err)?;
                encode_bytes(&diffs)
            }
            RpcRequest::LoadCommitWorktreeFileDiffs {
                context,
                oid,
                changes_bytes,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let changes: Vec<FileChange> = decode_bytes(&changes_bytes, "FileChange list")?;
                if changes.len() > super::MAX_BATCH_DIFF_TARGETS {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        format!(
                            "batch diff target count {} exceeds limit {}",
                            changes.len(),
                            super::MAX_BATCH_DIFF_TARGETS
                        ),
                    ));
                }
                let diffs = githunk_git_core::load_commit_worktree_file_diffs(&ctx, &oid, &changes)
                    .map_err(git_err)?;
                encode_bytes(&diffs)
            }
            RpcRequest::LoadSubmoduleConflictDiff {
                context,
                relative_path,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.validate_wire_context(&context)?;
                let diff =
                    githunk_git_core::load_submodule_conflict_diff(&ctx, Path::new(&relative_path))
                        .map_err(git_err)?;
                encode_bytes(&diff)
            }
            RpcRequest::LoadRepoFileContent {
                context,
                relative_path,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.validate_wire_context(&context)?;
                let preview =
                    githunk_git_core::load_repo_file_content(&ctx, Path::new(&relative_path))
                        .map_err(git_err)?;
                encode_bytes(&preview)
            }
            RpcRequest::ListRepositoryFiles { context } => {
                let ctx = self.validate_wire_context(&context)?;
                let files =
                    githunk_git_core::list_repository_files(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::Paths(
                    files
                        .into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect(),
                ))
            }
            RpcRequest::HeadCommitMessage { context } => {
                let ctx = self.validate_wire_context(&context)?;
                let msg =
                    githunk_git_core::head_commit_message(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::OptionalText(msg))
            }
            RpcRequest::LoadCommitTemplate { context } => {
                let ctx = self.validate_wire_context(&context)?;
                let tpl =
                    githunk_git_core::load_commit_template(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::OptionalText(tpl))
            }
            RpcRequest::LoadMergeMessage { context } => {
                let ctx = self.resolve_allowed_repo(&context.work_dir)?;
                let merge_msg_path = ctx.git_dir.join("MERGE_MSG");
                let msg = match std::fs::symlink_metadata(&merge_msg_path) {
                    Ok(meta) if meta.file_type().is_file() => {
                        match githunk_plugin_remote_proto::canonicalize_within_root(
                            &ctx.git_dir,
                            &merge_msg_path,
                        ) {
                            Ok(resolved) => {
                                use std::io::Read as _;
                                const MAX_MERGE_MSG_BYTES: u64 = 256 * 1024;
                                std::fs::File::open(&resolved).ok().and_then(|file| {
                                    let mut buf = Vec::new();
                                    file.take(MAX_MERGE_MSG_BYTES).read_to_end(&mut buf).ok()?;
                                    String::from_utf8(buf).ok()
                                })
                            }
                            Err(_) => None,
                        }
                    }
                    _ => None,
                };
                Ok(RpcResponse::OptionalText(msg))
            }
            RpcRequest::ReadGitUserIdentity { context } => {
                let ctx = self.validate_wire_context(&context)?;
                let read_key = |key: &str| {
                    self.cli
                        .output_unchecked(&ctx.work_dir, &["config", "--get", key], None)
                        .ok()
                        .filter(|out| out.status.success())
                        .and_then(|out| {
                            let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                            (!text.is_empty()).then_some(text)
                        })
                };
                let identity = (read_key("user.name"), read_key("user.email"));
                encode_bytes(&identity)
            }
            RpcRequest::ResolveRefHex { context, reference } => {
                validate_ref_arg(&reference, "reference")?;
                let ctx = self.validate_wire_context(&context)?;
                let trimmed = reference.trim();
                if let Some(hex) = githunk_git_core::operations::resolve_ref_hex(&ctx, trimmed) {
                    return Ok(RpcResponse::OptionalText(Some(hex)));
                }
                let out = self
                    .cli
                    .output_unchecked(&ctx.work_dir, &["rev-parse", "--verify", trimmed], None)
                    .map_err(git_err)?;
                if !out.status.success() {
                    return Ok(RpcResponse::OptionalText(None));
                }
                let hex = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                Ok(RpcResponse::OptionalText((!hex.is_empty()).then_some(hex)))
            }
            RpcRequest::TagAnnotation { context, tag } => {
                validate_ref_arg(&tag, "tag")?;
                let ctx = self.validate_wire_context(&context)?;
                let note = githunk_git_core::tag_annotation(&self.cli, &ctx, tag.trim())
                    .map_err(git_err)?;
                Ok(RpcResponse::OptionalText(note))
            }
            RpcRequest::MergeBaseOid {
                context,
                left,
                right,
            } => {
                validate_ref_arg(&left, "left ref")?;
                validate_ref_arg(&right, "right ref")?;
                let ctx = self.validate_wire_context(&context)?;
                let oid =
                    githunk_git_core::merge_base_oid(&ctx, &self.cli, left.trim(), right.trim())
                        .map_err(git_err)?;
                Ok(RpcResponse::OptionalOid(oid))
            }
            RpcRequest::IsAncestorOid {
                context,
                ancestor,
                descendant,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let res = githunk_git_core::is_ancestor_oid(&ctx, &self.cli, ancestor, descendant)
                    .map_err(git_err)?;
                Ok(RpcResponse::Bool(res))
            }
            RpcRequest::LoadRangeAuthorSummary {
                context,
                base_oid,
                target_oid,
                use_mailmap,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let summary = githunk_git_core::load_range_author_summary(
                    &ctx,
                    &self.cli,
                    base_oid,
                    target_oid,
                    use_mailmap,
                )
                .map_err(git_err)?;
                encode_bytes(&summary)
            }
            RpcRequest::RepoHasRemotes { context } => {
                let ctx = self.validate_wire_context(&context)?;
                Ok(RpcResponse::Bool(githunk_git_core::repo_has_remotes(&ctx)))
            }
            RpcRequest::RepoHasFetchableSubmodules { context } => {
                let ctx = self.validate_wire_context(&context)?;
                Ok(RpcResponse::Bool(
                    githunk_git_core::repo_has_fetchable_submodules(&ctx),
                ))
            }
            RpcRequest::RepoUsesGitLfs { context } => {
                let ctx = self.validate_wire_context(&context)?;
                Ok(RpcResponse::Bool(githunk_git_core::repo_uses_git_lfs(
                    &ctx.work_dir,
                )))
            }
            RpcRequest::IsGitLfsAvailable { context } => {
                let ctx = self.validate_wire_context(&context)?;
                Ok(RpcResponse::Bool(githunk_git_core::is_git_lfs_available(
                    &self.cli,
                    &ctx.work_dir,
                )))
            }
            RpcRequest::EvictRepoCache {
                work_dir,
                common_dir,
            } => {
                if let Ok(wd) = self.validate_and_canonicalize_dir(&work_dir) {
                    let cd = common_dir
                        .as_deref()
                        .and_then(|c| self.validate_and_canonicalize_dir(c).ok());
                    githunk_git_core::evict_cached_repo(&wd, cd.as_deref());
                }
                Ok(RpcResponse::Unit)
            }

            // --- Full write operations ---
            RpcRequest::StageDirectory {
                repo_path,
                relative_dir,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_dir).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::stage_directory(&self.cli, &ctx, Path::new(&relative_dir))
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::UnstageDirectory {
                repo_path,
                relative_dir,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_dir).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::unstage_directory(&self.cli, &ctx, Path::new(&relative_dir))
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DiscardSubmoduleChanges {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::discard_submodule_changes(
                    &self.cli,
                    &ctx,
                    Path::new(&relative_path),
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DeleteWorktreeFile {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::delete_worktree_file(&ctx, Path::new(&relative_path))
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ResolveSubmoduleConflict {
                repo_path,
                relative_path,
                resolution_bytes,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let resolution: SubmoduleConflictResolution =
                    decode_bytes(&resolution_bytes, "SubmoduleConflictResolution")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                self.ensure_path_is_unmerged(&ctx, &relative_path)?;
                githunk_git_core::resolve_submodule_conflict(
                    &self.cli,
                    &ctx,
                    Path::new(&relative_path),
                    resolution,
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::IgnorePattern { repo_path, pattern } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::ignore_pattern(&ctx, &pattern).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CommitSubmodule {
                repo_path,
                relative_path,
                message,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::commit_submodule(
                    &self.cli,
                    &ctx,
                    Path::new(&relative_path),
                    &message,
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CheckoutRemoteBranch {
                repo_path,
                remote_branch,
                local_branch,
                create_tracking,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&remote_branch, "remote branch")?;
                validate_ref_arg(&local_branch, "local branch")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::checkout_remote_branch(
                    &self.cli,
                    &ctx,
                    remote_branch.trim(),
                    local_branch.trim(),
                    create_tracking,
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RestoreFileFromRevision {
                repo_path,
                revision,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&revision, "revision")?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::resolve_worktree_path(&ctx.work_dir, Path::new(&relative_path))
                    .map_err(|e| RpcError::new(RpcErrorCode::InvalidPath, e.to_string()))?;
                self.cli
                    .run(
                        &ctx.work_dir,
                        &["checkout", revision.trim(), "--", &relative_path],
                    )
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CheckoutTag { repo_path, tag } => {
                self.ensure_writable()?;
                validate_ref_arg(&tag, "tag")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::checkout_tag(&self.cli, &ctx, tag.trim()).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DeleteRemoteBranch {
                repo_path,
                remote,
                branch,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&remote, "remote")?;
                validate_ref_arg(&branch, "branch")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::delete_remote_branch(
                    &self.cli,
                    &ctx,
                    remote.trim(),
                    branch.trim(),
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::SetUpstream {
                repo_path,
                tracking,
                branch,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&tracking, "tracking")?;
                validate_ref_arg(&branch, "branch")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::set_upstream(&self.cli, &ctx, tracking.trim(), branch.trim())
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ResetBranchToRemote {
                repo_path,
                remote_branch,
                local_branch,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&remote_branch, "remote branch")?;
                validate_ref_arg(&local_branch, "local branch")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::reset_branch_to_remote(
                    &self.cli,
                    &ctx,
                    remote_branch.trim(),
                    local_branch.trim(),
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::AnnotateTag {
                repo_path,
                tag,
                message,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&tag, "tag")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::annotate_tag(&self.cli, &ctx, tag.trim(), &message)
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DeleteRemoteTag {
                repo_path,
                remote,
                tag,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&remote, "remote")?;
                validate_ref_arg(&tag, "tag")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::delete_remote_tag(&self.cli, &ctx, remote.trim(), tag.trim())
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::PushTag {
                repo_path,
                remote,
                tag,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&remote, "remote")?;
                validate_ref_arg(&tag, "tag")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::push_tag(&self.cli, &ctx, remote.trim(), tag.trim())
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            other => self.dispatch_full_parity_extended(other),
        }
    }
}
