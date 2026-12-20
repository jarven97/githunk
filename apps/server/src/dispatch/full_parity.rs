use std::path::{Path, PathBuf};

use githunk_git_core::RepoContextExt;
use githunk_git_types::{
    BatchPullStrategy, BisectMark, CommitPair, CommitPatchKind, FileChange, RebasePlanItem,
    RepoContext, RepoSnapshot, Rewrite, SubmoduleConflictResolution, WatchScope,
};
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

fn encode_bytes<T: serde::Serialize>(val: &T) -> Result<RpcResponse, RpcError> {
    encode_payload(val).map(RpcResponse::Bytes).map_err(|e| {
        RpcError::new(
            RpcErrorCode::Internal,
            format!("encode payload failed: {e}"),
        )
    })
}

fn decode_bytes<T: serde::de::DeserializeOwned>(bytes: &[u8], label: &str) -> Result<T, RpcError> {
    decode_payload(bytes).map_err(|e| {
        RpcError::new(
            RpcErrorCode::InvalidRequest,
            format!("decode {label} failed: {e}"),
        )
    })
}

fn encode_json<T: serde::Serialize>(val: &T) -> Result<RpcResponse, RpcError> {
    serde_json::to_string(val)
        .map(RpcResponse::Text)
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("encode json failed: {e}")))
}

fn decode_json<T: serde::de::DeserializeOwned>(raw: &str, label: &str) -> Result<T, RpcError> {
    serde_json::from_str(raw).map_err(|e| {
        RpcError::new(
            RpcErrorCode::InvalidRequest,
            format!("decode {label} json failed: {e}"),
        )
    })
}

fn git_err(err: impl std::fmt::Display) -> RpcError {
    RpcError::new(RpcErrorCode::GitError, err.to_string())
}

fn validate_server_remote_url(url: &str, require_network: bool) -> Result<(), RpcError> {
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

fn validate_review_record_id(id: &str) -> Result<(), RpcError> {
    if id.is_empty() || id.contains(['/', '\\', '\0']) || id.contains("..") {
        return Err(RpcError::new(
            RpcErrorCode::InvalidPath,
            "invalid review record identifier",
        ));
    }
    Ok(())
}

fn io_err(err: impl std::fmt::Display) -> RpcError {
    RpcError::new(RpcErrorCode::Internal, err.to_string())
}

impl ServerState {
    /// Validates a target path that may not exist yet (e.g. `clone`, `init`,
    /// `worktree add`) by verifying its nearest existing ancestor against
    /// `allowed_root` and rejecting `..` traversal components.
    fn validate_new_target_path(&self, raw: &str) -> Result<PathBuf, RpcError> {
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

    fn validate_snapshot_context(&self, snapshot: &mut RepoSnapshot) -> Result<(), RpcError> {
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
                let ctx = self.validate_wire_context(&context)?;
                let msg = std::fs::read_to_string(ctx.git_dir.join("MERGE_MSG")).ok();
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
            RpcRequest::StashFile {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::stash_file(&self.cli, &ctx, Path::new(&relative_path))
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StashDirectory {
                repo_path,
                relative_dir,
                message,
                include_untracked,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_dir).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::stash_directory(
                    &self.cli,
                    &ctx,
                    Path::new(&relative_dir),
                    message.as_deref(),
                    include_untracked,
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::FetchRemote { repo_path, name } => {
                self.ensure_writable()?;
                validate_ref_arg(&name, "remote name")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::fetch_remote(&self.cli, &ctx, name.trim()).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::PullBranch {
                repo_path,
                remote,
                remote_branch,
                local_branch,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&remote, "remote")?;
                validate_ref_arg(&remote_branch, "remote branch")?;
                validate_ref_arg(&local_branch, "local branch")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::pull_branch(
                    &self.cli,
                    &ctx,
                    remote.trim(),
                    remote_branch.trim(),
                    local_branch.trim(),
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::PullFromRemoteBranchAndTrack {
                repo_path,
                mode,
                remote,
                remote_branch,
                local_branch,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&remote, "remote")?;
                validate_ref_arg(&remote_branch, "remote branch")?;
                if let Some(lb) = local_branch.as_deref() {
                    validate_ref_arg(lb, "local branch")?;
                }
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::pull_from_remote_branch_and_track(
                    &self.cli,
                    &ctx,
                    pull_mode_from_wire(mode),
                    remote.trim(),
                    remote_branch.trim(),
                    local_branch.as_deref().map(str::trim),
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::BatchPullRepository {
                path,
                strategy_bytes,
            } => {
                self.ensure_writable()?;
                let canonical = self.validate_and_canonicalize_dir(&path)?;
                let strategy: BatchPullStrategy =
                    decode_bytes(&strategy_bytes, "BatchPullStrategy")?;
                let repo_lock = RepoContext::open(&canonical)
                    .ok()
                    .map(|ctx| self.repo_write_lock(&ctx.common_dir));
                let _write_guard = repo_lock
                    .as_ref()
                    .map(|lock| lock.lock().unwrap_or_else(|e| e.into_inner()));
                let outcome =
                    githunk_git_core::batch_pull_repository(&self.cli, &canonical, strategy);
                encode_bytes(&outcome)
            }
            RpcRequest::PushBranch {
                repo_path,
                remote,
                local_branch,
                remote_branch,
                force,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&remote, "remote")?;
                validate_ref_arg(&local_branch, "local branch")?;
                validate_ref_arg(&remote_branch, "remote branch")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                if force {
                    githunk_git_core::push_branch_force(
                        &self.cli,
                        &ctx,
                        remote.trim(),
                        local_branch.trim(),
                        remote_branch.trim(),
                    )
                    .map_err(git_err)?;
                } else {
                    githunk_git_core::push_branch(
                        &self.cli,
                        &ctx,
                        remote.trim(),
                        local_branch.trim(),
                        remote_branch.trim(),
                    )
                    .map_err(git_err)?;
                }
                Ok(RpcResponse::Unit)
            }
            RpcRequest::PushToRemoteBranchAndTrack {
                repo_path,
                remote,
                local_branch,
                remote_branch,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&remote, "remote")?;
                validate_ref_arg(&local_branch, "local branch")?;
                validate_ref_arg(&remote_branch, "remote branch")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::push_to_remote_branch_and_track(
                    &self.cli,
                    &ctx,
                    remote.trim(),
                    local_branch.trim(),
                    remote_branch.trim(),
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::AddRemote {
                repo_path,
                name,
                fetch_url,
                push_url,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&name, "remote name")?;
                let scoped = self.config.allowed_root.is_some();
                validate_server_remote_url(&fetch_url, scoped)?;
                if let Some(push) = push_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    validate_server_remote_url(push, scoped)?;
                }
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::add_remote(
                    &self.cli,
                    &ctx,
                    name.trim(),
                    &fetch_url,
                    push_url.as_deref(),
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::EditRemote {
                repo_path,
                current_name,
                new_name,
                fetch_url,
                push_url,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&current_name, "current remote name")?;
                validate_ref_arg(&new_name, "new remote name")?;
                let scoped = self.config.allowed_root.is_some();
                validate_server_remote_url(&fetch_url, scoped)?;
                if let Some(push) = push_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    validate_server_remote_url(push, scoped)?;
                }
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::edit_remote(
                    &self.cli,
                    &ctx,
                    current_name.trim(),
                    new_name.trim(),
                    &fetch_url,
                    push_url.as_deref(),
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RemoveRemote { repo_path, name } => {
                self.ensure_writable()?;
                validate_ref_arg(&name, "remote name")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::remove_remote(&self.cli, &ctx, name.trim()).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::AddWorktree {
                repo_path,
                worktree_path,
                branch,
                start,
            } => {
                self.ensure_writable()?;
                if let Some(b) = branch.as_deref() {
                    validate_ref_arg(b, "branch")?;
                }
                validate_ref_arg(&start, "start ref")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let target = self.validate_new_target_path(&worktree_path)?;
                githunk_git_core::add_worktree(
                    &self.cli,
                    &ctx,
                    &target,
                    branch.as_deref().map(str::trim),
                    start.trim(),
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RemoveWorktree {
                repo_path,
                worktree_path,
                force,
            } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let target = self.validate_and_canonicalize_dir(&worktree_path)?;
                if force {
                    githunk_git_core::remove_worktree_force(&self.cli, &ctx, &target)
                        .map_err(git_err)?;
                } else {
                    githunk_git_core::remove_worktree(&self.cli, &ctx, &target).map_err(git_err)?;
                }
                Ok(RpcResponse::Unit)
            }
            RpcRequest::AddSubmodule {
                repo_path,
                url,
                path,
            } => {
                self.ensure_writable()?;
                validate_server_remote_url(&url, self.config.allowed_root.is_some())?;
                if let Some(rel) = path.as_deref() {
                    validate_repo_relative_path(rel).map_err(map_path_error)?;
                }
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::add_submodule(&self.cli, &ctx, &url, path.as_deref())
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::InitSubmodule {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::init_submodule(&self.cli, &ctx, Path::new(&relative_path))
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::UpdateSubmodule {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::update_submodule(&self.cli, &ctx, Path::new(&relative_path))
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RemoveSubmodule {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::remove_submodule(&self.cli, &ctx, Path::new(&relative_path))
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }

            // --- Full advanced Git operations ---
            RpcRequest::LoadFileBlame {
                repo_path,
                rev,
                relative_path,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                if let Some(r) = rev.as_deref() {
                    validate_ref_arg(r, "revision")?;
                }
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let blame = githunk_git_core::load_file_blame(
                    &ctx,
                    &self.cli,
                    rev.as_deref().map(str::trim),
                    Path::new(&relative_path),
                )
                .map_err(git_err)?;
                encode_bytes(&blame)
            }
            RpcRequest::LoadFileHistory {
                repo_path,
                relative_path,
                limit,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let entries = githunk_git_core::load_file_history(
                    &ctx,
                    &self.cli,
                    Path::new(&relative_path),
                    limit as usize,
                )
                .map_err(git_err)?;
                encode_bytes(&entries)
            }
            RpcRequest::LoadLineHistory {
                repo_path,
                relative_path,
                start_line,
                end_line,
                limit,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let entries = githunk_git_core::load_line_history(
                    &ctx,
                    &self.cli,
                    Path::new(&relative_path),
                    start_line as usize,
                    end_line as usize,
                    limit as usize,
                )
                .map_err(git_err)?;
                encode_bytes(&entries)
            }
            RpcRequest::AbortMerge { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::abort_merge(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ContinueMerge { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::continue_merge(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::AbortCherryPick { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::abort_cherry_pick(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ContinueCherryPick { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::continue_cherry_pick(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::AbortRevert { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::abort_revert(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ContinueRevert { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::continue_revert(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ApplyPatch { repo_path, patch } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::apply_patch(&self.cli, &ctx, &patch).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RewriteCommit {
                repo_path,
                oid,
                operation_bytes,
                message,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&oid, "oid")?;
                let op: Rewrite = decode_bytes(&operation_bytes, "Rewrite")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::rewrite(&self.cli, &ctx, oid.trim(), op, message.as_deref())
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::LoadRebasePlan {
                repo_path,
                base_oid,
            } => {
                validate_ref_arg(&base_oid, "base oid")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let plan = githunk_git_core::load_rebase_plan(&self.cli, &ctx, base_oid.trim())
                    .map_err(git_err)?;
                encode_bytes(&plan)
            }
            RpcRequest::ExecuteInteractiveRebase {
                repo_path,
                base_oid,
                plan_bytes,
            } => {
                self.ensure_writable()?;
                if let Some(b) = base_oid.as_deref() {
                    validate_ref_arg(b, "base oid")?;
                }
                let plan: Vec<RebasePlanItem> = decode_bytes(&plan_bytes, "RebasePlanItem list")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::execute_interactive_rebase(
                    &self.cli,
                    &ctx,
                    base_oid.as_deref().map(str::trim),
                    &plan,
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::AbortRebase { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::abort_rebase(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ContinueRebase { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::continue_rebase(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::SkipRebase { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::skip_rebase(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::BisectStatus { repo_path } => {
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let status = githunk_git_core::bisect_status(&ctx, &self.cli);
                encode_bytes(&status)
            }
            RpcRequest::BisectStart {
                repo_path,
                bad_rev,
                good_rev,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&bad_rev, "bad rev")?;
                validate_ref_arg(&good_rev, "good rev")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let output = githunk_git_core::bisect_start(
                    &self.cli,
                    &ctx,
                    bad_rev.trim(),
                    good_rev.trim(),
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Text(output))
            }
            RpcRequest::BisectMark {
                repo_path,
                mark_bytes,
            } => {
                self.ensure_writable()?;
                let mark: BisectMark = decode_bytes(&mark_bytes, "BisectMark")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let output =
                    githunk_git_core::bisect_mark(&self.cli, &ctx, mark).map_err(git_err)?;
                Ok(RpcResponse::Text(output))
            }
            RpcRequest::BisectReset { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::bisect_reset(&self.cli, &ctx).map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CloneRepository {
                url,
                destination,
                branch,
                recursive,
                options,
            } => {
                self.ensure_writable()?;
                validate_server_remote_url(&url, self.config.allowed_root.is_some())?;
                let opts = options.unwrap_or_else(|| githunk_git_types::CloneOptions {
                    branch: branch.clone(),
                    recursive,
                    ..githunk_git_types::CloneOptions::default()
                });
                if let Some(b) = opts.branch.as_deref() {
                    validate_ref_arg(b, "branch")?;
                }
                let dest = self.validate_new_target_path(&destination)?;
                githunk_git_core::clone_repository_with_options(&self.cli, &url, &dest, &opts)
                    .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::InitRepository {
                path,
                initial_branch,
            } => {
                self.ensure_writable()?;
                if let Some(b) = initial_branch.as_deref() {
                    validate_ref_arg(b, "initial branch")?;
                }
                let dest = self.validate_new_target_path(&path)?;
                githunk_git_core::init_repository(
                    &self.cli,
                    &dest,
                    initial_branch.as_deref().map(str::trim),
                )
                .map_err(git_err)?;
                Ok(RpcResponse::Unit)
            }

            // --- Review Ledger persistence ---
            RpcRequest::ReviewQueryRecords { query_json } => {
                let query: ReviewQuery = decode_json(&query_json, "ReviewQuery")?;
                let records = self.review_store.query_records(&query).map_err(io_err)?;
                encode_json(&records)
            }
            RpcRequest::ReviewSaveRecord { record_json } => {
                self.ensure_writable()?;
                let record: ReviewRecord = decode_json(&record_json, "ReviewRecord")?;
                validate_review_record_id(&record.id)?;
                if let Some(sub) = record.submodule_path.as_deref() {
                    validate_repo_relative_path(sub).map_err(map_path_error)?;
                }
                self.review_store.save_record(&record).map_err(io_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ReviewDeleteRecord { id, created_at } => {
                self.ensure_writable()?;
                validate_review_record_id(&id)?;
                let deleted = self
                    .review_store
                    .delete_record(&id, created_at)
                    .map_err(io_err)?;
                Ok(RpcResponse::Bool(deleted))
            }
            RpcRequest::ReviewLoadAllRecords => {
                let records = self.review_store.load_all_records().map_err(io_err)?;
                encode_json(&records)
            }
            RpcRequest::ReviewFindLatestForTarget {
                repo_id,
                submodule_path,
                target_json,
            } => {
                if let Some(sub) = submodule_path.as_deref() {
                    validate_repo_relative_path(sub).map_err(map_path_error)?;
                }
                let target: ReviewTarget = decode_json(&target_json, "ReviewTarget")?;
                let found = self
                    .review_store
                    .find_latest_record_for_target(&repo_id, submodule_path.as_deref(), &target)
                    .map_err(io_err)?;
                encode_json(&found)
            }
            RpcRequest::ReviewLoadBookmarks => {
                let mut bookmarks = self.review_store.load_bookmarks().map_err(io_err)?;
                if let Some(root) = self.config.allowed_root.as_deref() {
                    bookmarks.retain(|b| {
                        githunk_plugin_remote_proto::canonicalize_within_root(
                            root,
                            &b.repo_common_dir,
                        )
                        .is_ok()
                    });
                }
                encode_json(&bookmarks)
            }
            RpcRequest::ReviewBookmarkFor {
                common_dir,
                branch_ref,
            } => {
                let canon_dir = self.validate_and_canonicalize_dir(&common_dir)?;
                let found = self
                    .review_store
                    .bookmark_for(&canon_dir, &branch_ref)
                    .map_err(io_err)?;
                encode_json(&found)
            }
            RpcRequest::ReviewUpsertBookmark { bookmark_json } => {
                self.ensure_writable()?;
                let mut bookmark: BranchReviewBookmark =
                    decode_json(&bookmark_json, "BranchReviewBookmark")?;
                let canon_dir = self.canonicalize_allowed_path(&bookmark.repo_common_dir)?;
                bookmark.repo_common_dir = canon_dir;
                self.review_store
                    .upsert_bookmark(bookmark)
                    .map_err(io_err)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ReviewRemoveBookmark {
                common_dir,
                branch_ref,
            } => {
                self.ensure_writable()?;
                let canon_dir = self.validate_and_canonicalize_dir(&common_dir)?;
                let removed = self
                    .review_store
                    .remove_bookmark(&canon_dir, &branch_ref)
                    .map_err(io_err)?;
                Ok(RpcResponse::Bool(removed))
            }
            RpcRequest::ReviewStats => {
                let stats = self.review_store.stats();
                encode_json(&stats)
            }

            // --- Watch RPCs handled at WebSocket transport layer ---
            RpcRequest::WatchSubscribe { .. } | RpcRequest::WatchUnsubscribe { .. } => {
                Ok(RpcResponse::Unit)
            }

            other => Err(RpcError::new(
                RpcErrorCode::Internal,
                format!("unhandled RPC request: {other:?}"),
            )),
        }
    }
}
