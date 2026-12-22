use super::super::*;
use super::*;

impl ServerState {
    pub(super) fn dispatch_full_parity_extended(
        &self,
        request: RpcRequest,
    ) -> Result<RpcResponse, RpcError> {
        match request {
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
                let opts = options.unwrap_or_else(|| githunk_core::CloneOptions {
                    branch: branch.clone(),
                    recursive,
                    ..githunk_core::CloneOptions::default()
                });
                if let Some(b) = opts.branch.as_deref() {
                    validate_ref_arg(b, "branch")?;
                }
                if !opts.custom_flags.is_empty() {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        "custom clone flags are not allowed on remote server",
                    ));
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
