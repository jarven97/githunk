use super::*;

impl ServerState {
    pub(super) fn dispatch(
        &self,
        session: &SessionAuth,
        request: RpcRequest,
    ) -> Result<RpcResponse, RpcError> {
        match &request {
            RpcRequest::Handshake { .. } | RpcRequest::Ping => {}
            _ if !session.is_authenticated() => {
                return Err(RpcError::new(
                    RpcErrorCode::Unauthorized,
                    "authentication required; send Handshake first",
                ));
            }
            _ => {}
        }

        let repo_write_lock_arc = if let Some(repo_path) = mutating_repo_path(&request) {
            self.ensure_writable()?;
            let ctx = self.resolve_allowed_repo(repo_path)?;
            Some(self.repo_write_lock(&ctx.common_dir))
        } else {
            None
        };
        let _repo_write_guard = repo_write_lock_arc
            .as_ref()
            .map(|lock| lock.lock().unwrap_or_else(|e| e.into_inner()));

        self.dispatch_basic(session, request)
    }

    fn dispatch_basic(
        &self,
        session: &SessionAuth,
        request: RpcRequest,
    ) -> Result<RpcResponse, RpcError> {
        match request {
            RpcRequest::Handshake {
                protocol_version,
                client_name: _,
                auth_token,
            } => {
                if protocol_version != PROTOCOL_VERSION {
                    return Err(RpcError::new(
                        RpcErrorCode::ProtocolMismatch,
                        format!(
                            "unsupported protocol version {protocol_version}, expected {PROTOCOL_VERSION}"
                        ),
                    ));
                }
                if !session.is_authenticated() && !self.is_authorized(auth_token.as_deref()) {
                    return Err(RpcError::new(
                        RpcErrorCode::Unauthorized,
                        "invalid or missing auth token",
                    ));
                }
                session.mark_authenticated();
                Ok(RpcResponse::Handshake(self.capabilities()))
            }
            RpcRequest::Ping => Ok(RpcResponse::Pong),
            RpcRequest::DiscoverRepos => {
                let repos = self.discover_repos_under_root();
                Ok(RpcResponse::DiscoveredRepos(
                    repos.into_iter().map(repo_summary_to_wire).collect(),
                ))
            }
            RpcRequest::OpenRepo { path } => {
                let ctx = self.resolve_allowed_repo(&path)?;
                Ok(RpcResponse::RepoOpened(repo_context_to_wire(&ctx)))
            }
            RpcRequest::ListChanges { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let changes = backend.list_changes().map_err(map_backend_error)?;
                Ok(RpcResponse::Changes(
                    changes.into_iter().map(file_change_to_wire).collect(),
                ))
            }
            RpcRequest::HeadHex { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let head = backend.head_hex().map_err(map_backend_error)?;
                Ok(RpcResponse::HeadHex(head))
            }
            RpcRequest::ListRefs { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let refs = backend.list_refs().map_err(map_backend_error)?;
                Ok(RpcResponse::Refs(
                    refs.into_iter().map(ref_info_to_wire).collect(),
                ))
            }
            RpcRequest::ListStashes { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let stashes = backend.list_stashes().map_err(map_backend_error)?;
                Ok(RpcResponse::Stashes(
                    stashes.into_iter().map(stash_entry_to_wire).collect(),
                ))
            }
            RpcRequest::ListWorktrees { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let worktrees = backend.list_worktrees().map_err(map_backend_error)?;
                Ok(RpcResponse::Worktrees(
                    worktrees.into_iter().map(worktree_info_to_wire).collect(),
                ))
            }
            RpcRequest::ListSubmodules { repo_path } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let submodules = backend.list_submodules().map_err(map_backend_error)?;
                Ok(RpcResponse::Submodules(
                    submodules.into_iter().map(submodule_info_to_wire).collect(),
                ))
            }
            RpcRequest::ListCommits { repo_path, limit } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let commits = backend
                    .list_commits(limit as usize)
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::Commits(
                    commits.into_iter().map(commit_summary_to_wire).collect(),
                ))
            }
            RpcRequest::FileDiff {
                repo_path,
                relative_path,
                staged,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let backend = self.open_repo_backend(&repo_path)?;
                let diff = backend
                    .file_diff(Path::new(&relative_path), staged)
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::FileDiff(file_diff_data_to_wire(diff)))
            }
            RpcRequest::CommitChanges { repo_path, oid } => {
                let backend = self.open_repo_backend(&repo_path)?;
                let changes = backend.commit_changes(&oid).map_err(map_backend_error)?;
                Ok(RpcResponse::Changes(
                    changes.into_iter().map(file_change_to_wire).collect(),
                ))
            }
            RpcRequest::CommitFileDiff {
                repo_path,
                oid,
                relative_path,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let backend = self.open_repo_backend(&repo_path)?;
                let diff = backend
                    .commit_file_diff(&oid, Path::new(&relative_path))
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::FileDiff(file_diff_data_to_wire(diff)))
            }
            RpcRequest::BatchFileDiffs { repo_path, targets } => {
                if targets.len() > MAX_BATCH_DIFF_TARGETS {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        format!(
                            "batch diff target count {} exceeds limit {MAX_BATCH_DIFF_TARGETS}",
                            targets.len()
                        ),
                    ));
                }
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let backend = LocalRepoBackend::new(ctx.clone(), self.cli.clone());
                let mut diffs = Vec::with_capacity(targets.len());
                for target in targets {
                    let diff = match target {
                        WireBatchFileDiffTarget::Worktree {
                            relative_path,
                            staged,
                        } => {
                            validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                            backend
                                .file_diff(Path::new(&relative_path), staged)
                                .map_err(map_backend_error)?
                        }
                        WireBatchFileDiffTarget::Commit { oid, relative_path } => {
                            validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                            backend
                                .commit_file_diff(&oid, Path::new(&relative_path))
                                .map_err(map_backend_error)?
                        }
                        WireBatchFileDiffTarget::CommitPair {
                            base_oid,
                            target_oid,
                            relative_path,
                        } => {
                            validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                            let _ = parse_oid_hex(&base_oid, "base_oid")?;
                            let _ = parse_oid_hex(&target_oid, "target_oid")?;
                            build_commit_pair_file_diff(
                                &self.cli,
                                &ctx.work_dir,
                                &base_oid,
                                &target_oid,
                                relative_path,
                            )
                        }
                    };
                    diffs.push(file_diff_data_to_wire(diff));
                }
                Ok(RpcResponse::BatchFileDiffs(diffs))
            }
            RpcRequest::StageFile {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend
                    .stage_file(Path::new(&relative_path))
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::UnstageFile {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend
                    .unstage_file(Path::new(&relative_path))
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DiscardFile {
                repo_path,
                relative_path,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend
                    .discard_file(Path::new(&relative_path))
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CheckoutRef {
                repo_path,
                ref_name,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&ref_name, "ref name")?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend
                    .checkout_ref(ref_name.trim())
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::Commit { repo_path, message } => {
                self.ensure_writable()?;
                if message.trim().is_empty() {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        "commit message cannot be empty",
                    ));
                }
                let backend = self.open_repo_backend(&repo_path)?;
                backend.commit(&message).map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            other => self.dispatch_activity_and_storage(other),
        }
    }

    fn dispatch_activity_and_storage(&self, request: RpcRequest) -> Result<RpcResponse, RpcError> {
        match request {
            RpcRequest::ActivityResolveRepos { roots } => {
                if roots.len() > MAX_BATCH_DIFF_TARGETS {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        format!(
                            "activity root count {} exceeds limit {MAX_BATCH_DIFF_TARGETS}",
                            roots.len()
                        ),
                    ));
                }
                let mut resolved_roots = Vec::with_capacity(roots.len());
                for root in &roots {
                    resolved_roots.push(self.validate_and_canonicalize_dir(root)?);
                }
                let entries = self.activity.resolve_repositories(&resolved_roots);
                Ok(RpcResponse::ActivityRepos(
                    entries
                        .into_iter()
                        .map(activity_repo_entry_to_wire)
                        .collect(),
                ))
            }
            RpcRequest::ActivityReadUserEmails { repo_roots } => {
                if repo_roots.len() > MAX_BATCH_DIFF_TARGETS {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        format!(
                            "activity repo root count {} exceeds limit {MAX_BATCH_DIFF_TARGETS}",
                            repo_roots.len()
                        ),
                    ));
                }
                let mut resolved_roots = Vec::with_capacity(repo_roots.len());
                for root in &repo_roots {
                    resolved_roots.push(self.validate_and_canonicalize_dir(root)?);
                }
                let mut emails: Vec<String> = self
                    .activity
                    .read_configured_user_emails(&resolved_roots)
                    .into_iter()
                    .collect();
                emails.sort();
                Ok(RpcResponse::UserEmails(emails))
            }
            RpcRequest::ActivityScanHeadersIncremental {
                context,
                scope,
                use_mailmap,
                cached_fingerprint,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let scope = branch_scope_from_wire(&scope);
                let cached = cached_fingerprint
                    .map(|fp| cached_scan_from_fingerprint(ctx.common_dir.clone(), fp));
                let outcome = self
                    .activity
                    .scan_headers_incremental(&ctx, &scope, use_mailmap, cached.as_ref())
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::HeaderScan(header_scan_outcome_to_wire(
                    outcome,
                )))
            }
            RpcRequest::ActivityScanLineStatsForOids { context, oids } => {
                const MAX_ACTIVITY_OIDS_BATCH: usize = 10_000;
                if oids.len() > MAX_ACTIVITY_OIDS_BATCH {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        format!(
                            "activity OID count {} exceeds limit {MAX_ACTIVITY_OIDS_BATCH}",
                            oids.len()
                        ),
                    ));
                }
                let ctx = self.validate_wire_context(&context)?;
                let cache_dir = crate::storage::activity_cache_dir(&self.data_dir);
                let mut cached = {
                    let mut lru = self
                        .line_stats_lru
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    lru.get_or_load(&cache_dir, &ctx.common_dir)
                };
                let missing: Vec<[u8; 20]> = oids
                    .iter()
                    .copied()
                    .filter(|oid| !cached.contains_key(oid))
                    .collect();
                if !missing.is_empty() {
                    let scanned = self
                        .activity
                        .scan_line_stats_for_oids(&ctx, &missing)
                        .map_err(map_backend_error)?;
                    if !scanned.is_empty() {
                        let mut lru = self
                            .line_stats_lru
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        let mut latest = (*lru.get_or_load(&cache_dir, &ctx.common_dir)).clone();
                        latest.extend(scanned);
                        if !self.config.read_only {
                            let _ = crate::storage::save_line_stats_cache(
                                &cache_dir,
                                &ctx.common_dir,
                                &latest,
                            );
                        }
                        let arc_latest = Arc::new(latest);
                        cached = Arc::clone(&arc_latest);
                        lru.insert(ctx.common_dir.clone(), arc_latest);
                    }
                }
                let results = oids
                    .into_iter()
                    .filter_map(|oid| cached.get(&oid).map(|s| (oid, line_stats_to_wire(*s))))
                    .collect();
                Ok(RpcResponse::LineStats(results))
            }
            RpcRequest::ActivityScanLineStatsSince {
                context,
                scope,
                since_ts,
            } => {
                let ctx = self.validate_wire_context(&context)?;
                let scope = branch_scope_from_wire(&scope);
                let map = self
                    .activity
                    .scan_line_stats_since(&ctx, &scope, since_ts)
                    .map_err(map_backend_error)?;
                if !self.config.read_only && !map.is_empty() {
                    let cache_dir = crate::storage::activity_cache_dir(&self.data_dir);
                    let mut lru = self
                        .line_stats_lru
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let mut cached = (*lru.get_or_load(&cache_dir, &ctx.common_dir)).clone();
                    cached.extend(map.iter().map(|(&oid, &stats)| (oid, stats)));
                    let _ =
                        crate::storage::save_line_stats_cache(&cache_dir, &ctx.common_dir, &cached);
                    lru.insert(ctx.common_dir.clone(), Arc::new(cached));
                }
                Ok(RpcResponse::LineStats(
                    map.into_iter()
                        .map(|(oid, stats)| (oid, line_stats_to_wire(stats)))
                        .collect(),
                ))
            }
            RpcRequest::ActivityLoadCommitsSummary {
                context,
                oids,
                use_mailmap,
            } => {
                const MAX_ACTIVITY_OIDS_BATCH: usize = 10_000;
                if oids.len() > MAX_ACTIVITY_OIDS_BATCH {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        format!(
                            "activity OID count {} exceeds limit {MAX_ACTIVITY_OIDS_BATCH}",
                            oids.len()
                        ),
                    ));
                }
                let ctx = self.validate_wire_context(&context)?;
                let details = self
                    .activity
                    .load_commits_summary(&ctx, &oids, use_mailmap)
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::CommitsSummary(
                    details.into_iter().map(commit_detail_to_wire).collect(),
                ))
            }
            RpcRequest::LoadSettings => {
                let path = crate::storage::settings_path(&self.scoped_data_dir);
                let doc = crate::storage::read_optional_utf8(&path).map_err(|e| {
                    RpcError::new(RpcErrorCode::Internal, format!("read settings failed: {e}"))
                })?;
                Ok(RpcResponse::JsonDocument(doc))
            }
            RpcRequest::SaveSettings { json } => {
                self.ensure_writable()?;
                validate_json_object(&json, "settings")?;
                let _guard = self
                    .settings_write_lock
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let path = crate::storage::settings_path(&self.scoped_data_dir);
                crate::storage::write_atomic_bytes(&path, json.as_bytes()).map_err(|e| {
                    RpcError::new(RpcErrorCode::Internal, format!("save settings failed: {e}"))
                })?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::LoadKeymap => {
                let path = crate::storage::keymap_path(&self.scoped_data_dir);
                let doc = crate::storage::read_optional_utf8(&path).map_err(|e| {
                    RpcError::new(RpcErrorCode::Internal, format!("read keymap failed: {e}"))
                })?;
                Ok(RpcResponse::JsonDocument(doc))
            }
            RpcRequest::SaveKeymap { json } => {
                self.ensure_writable()?;
                validate_json_object(&json, "keymap")?;
                let _guard = self
                    .settings_write_lock
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let path = crate::storage::keymap_path(&self.scoped_data_dir);
                crate::storage::write_atomic_bytes(&path, json.as_bytes()).map_err(|e| {
                    RpcError::new(RpcErrorCode::Internal, format!("save keymap failed: {e}"))
                })?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::LoadWorkspaces => {
                let path = crate::storage::workspaces_path(&self.data_dir);
                let raw = crate::storage::read_optional_utf8(&path).map_err(|e| {
                    RpcError::new(
                        RpcErrorCode::Internal,
                        format!("read workspaces failed: {e}"),
                    )
                })?;
                let result = match (raw, self.config.allowed_root.as_deref()) {
                    (Some(text), Some(root)) => Some(
                        crate::storage::filter_workspaces_json_within_root(&text, root)
                            .map_err(|e| RpcError::new(RpcErrorCode::Internal, e))?,
                    ),
                    (raw, None) => raw,
                    (None, Some(_)) => None,
                };
                Ok(RpcResponse::JsonDocument(result))
            }
            RpcRequest::SaveWorkspaces { json } => {
                self.ensure_writable()?;
                let path = crate::storage::workspaces_path(&self.data_dir);
                let _guard = self
                    .workspaces_write_lock
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let payload = if let Some(root) = self.config.allowed_root.as_deref() {
                    let existing = crate::storage::read_optional_utf8(&path).map_err(|e| {
                        RpcError::new(
                            RpcErrorCode::Internal,
                            format!("read workspaces failed: {e}"),
                        )
                    })?;
                    crate::storage::merge_workspaces_json_within_root(
                        existing.as_deref(),
                        &json,
                        root,
                    )
                    .map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, e))?
                } else {
                    validate_json_object(&json, "workspaces")?;
                    json
                };
                crate::storage::write_atomic_bytes(&path, payload.as_bytes()).map_err(|e| {
                    RpcError::new(
                        RpcErrorCode::Internal,
                        format!("save workspaces failed: {e}"),
                    )
                })?;
                Ok(RpcResponse::Unit)
            }
            other => self.dispatch_git_ops(other),
        }
    }

    fn dispatch_git_ops(&self, request: RpcRequest) -> Result<RpcResponse, RpcError> {
        match request {
            RpcRequest::Fetch { repo_path } => {
                self.ensure_writable()?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend.fetch(false).map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::FetchBackground {
                repo_path,
                timeout_secs,
            } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let Some(mut guard) = self.try_acquire_bg_fetch(&ctx.common_dir) else {
                    return Ok(RpcResponse::Unit);
                };
                let repo_lock = self.repo_write_lock(&ctx.common_dir);
                let _write_guard = repo_lock.lock().unwrap_or_else(|e| e.into_inner());
                let timeout = Duration::from_secs(timeout_secs.unwrap_or(45).clamp(5, 300));
                githunk_git_core::operations::fetch_all_background_with_timeout(
                    &self.cli, &ctx, timeout, None,
                )
                .map_err(|err| RpcError::new(RpcErrorCode::GitError, err.to_string()))?;
                guard.succeeded = true;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::Pull { repo_path } => {
                self.ensure_writable()?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend.pull(false).map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::Push { repo_path } => {
                self.ensure_writable()?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend.push(false).map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StashPush { repo_path, message } => {
                self.ensure_writable()?;
                let backend = self.open_repo_backend(&repo_path)?;
                backend
                    .stash_save(message.as_deref(), false)
                    .map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StashPop {
                repo_path,
                reference,
            } => {
                self.ensure_writable()?;
                let backend = self.open_repo_backend(&repo_path)?;
                let index = reference.as_deref().and_then(|s| {
                    let s = s.trim();
                    s.strip_prefix("stash@{")
                        .and_then(|r| r.strip_suffix('}'))
                        .unwrap_or(s)
                        .parse::<usize>()
                        .ok()
                });
                backend.stash_pop(index).map_err(map_backend_error)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RevealInFileManager {
                repo_path,
                rel_path,
            } => {
                self.ensure_writable()?;
                self.ensure_terminal_allowed()?;
                let target = self.resolve_allowed_target(&repo_path, rel_path.as_deref())?;
                reveal_path_on_host(&target)?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::OpenInEditor {
                repo_path,
                rel_path,
                editor,
            } => {
                self.ensure_writable()?;
                self.ensure_terminal_allowed()?;
                let target = self.resolve_allowed_target(&repo_path, rel_path.as_deref())?;
                open_path_in_editor_on_host(&target, editor.as_deref())?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CreateBranch {
                repo_path,
                name,
                start_point,
                checkout,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&name, "branch name")?;
                let backend = self.open_repo_backend(&repo_path)?;
                let base = start_point
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(b) = base {
                    validate_ref_arg(b, "start point")?;
                }
                backend
                    .create_branch(name.trim(), base)
                    .map_err(map_backend_error)?;
                if checkout {
                    backend
                        .checkout_ref(name.trim())
                        .map_err(map_backend_error)?;
                }
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CreateTag {
                repo_path,
                name,
                target,
                message,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&name, "tag name")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let oid = target
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("HEAD");
                validate_ref_arg(oid, "tag target")?;
                let msg = message.as_deref().map(str::trim).filter(|s| !s.is_empty());
                githunk_git_core::operations::create_tag(&self.cli, &ctx, name.trim(), oid, msg)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StageAll { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::stage_all_changes(&self.cli, &ctx)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::UnstageAll { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::unstage_all_changes(&self.cli, &ctx)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DiscardAll { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::discard_all_changes(&self.cli, &ctx)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StagePatch { repo_path, patch } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::stage_patch(&self.cli, &ctx, &patch)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::UnstagePatch { repo_path, patch } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::unstage_patch(&self.cli, &ctx, &patch)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DiscardPatch { repo_path, patch } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::discard_patch(&self.cli, &ctx, &patch)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CommitWithOptions {
                repo_path,
                message,
                no_verify,
                amend,
            } => {
                self.ensure_writable()?;
                if message.trim().is_empty() {
                    return Err(RpcError::new(
                        RpcErrorCode::InvalidRequest,
                        "commit message cannot be empty",
                    ));
                }
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::commit(&self.cli, &ctx, &message, no_verify, amend)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DeleteBranch { repo_path, name } => {
                self.ensure_writable()?;
                validate_ref_arg(&name, "branch name")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::delete_branch(&self.cli, &ctx, name.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RenameBranch {
                repo_path,
                from,
                to,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&from, "source branch")?;
                validate_ref_arg(&to, "target branch")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::rename_branch(
                    &self.cli,
                    &ctx,
                    from.trim(),
                    to.trim(),
                )
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::DeleteTag { repo_path, name } => {
                self.ensure_writable()?;
                validate_ref_arg(&name, "tag name")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::delete_tag(&self.cli, &ctx, name.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StashApply {
                repo_path,
                reference,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&reference, "stash reference")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::stash_apply(&self.cli, &ctx, reference.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::StashDrop {
                repo_path,
                reference,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&reference, "stash reference")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::stash_drop(&self.cli, &ctx, reference.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::MergeBranch { repo_path, branch } => {
                self.ensure_writable()?;
                validate_ref_arg(&branch, "branch name")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::merge_branch(&self.cli, &ctx, branch.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RebaseOnto { repo_path, target } => {
                self.ensure_writable()?;
                validate_ref_arg(&target, "rebase target")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::rebase_onto(&self.cli, &ctx, target.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CherryPick { repo_path, oid } => {
                self.ensure_writable()?;
                validate_ref_arg(&oid, "commit oid")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::cherry_pick_commit(&self.cli, &ctx, oid.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::RevertCommit { repo_path, oid } => {
                self.ensure_writable()?;
                validate_ref_arg(&oid, "commit oid")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::revert_commit(&self.cli, &ctx, oid.trim())
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ResetCommit {
                repo_path,
                oid,
                mode,
            } => {
                self.ensure_writable()?;
                validate_ref_arg(&oid, "commit oid")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::reset_commit(
                    &self.cli,
                    &ctx,
                    oid.trim(),
                    reset_mode_from_wire(mode),
                )
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::PullWithMode { repo_path, mode } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::pull_with_mode(
                    &self.cli,
                    &ctx,
                    pull_mode_from_wire(mode),
                )
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::PushForce { repo_path } => {
                self.ensure_writable()?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                githunk_git_core::operations::push_force(&self.cli, &ctx)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::ConflictStages {
                repo_path,
                relative_path,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let stages =
                    githunk_git_core::load_conflict_stages(&ctx, Path::new(&relative_path))
                        .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::ConflictStages(conflict_stages_to_wire(stages)))
            }
            RpcRequest::WriteResolvedFile {
                repo_path,
                relative_path,
                content,
            } => {
                self.ensure_writable()?;
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                self.ensure_path_is_unmerged(&ctx, &relative_path)?;
                githunk_git_core::operations::write_resolved_file(
                    &self.cli,
                    &ctx,
                    Path::new(&relative_path),
                    &content,
                )
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Unit)
            }
            RpcRequest::CommitPairChanges {
                repo_path,
                base_oid,
                target_oid,
            } => {
                let base = parse_oid_hex(&base_oid, "base_oid")?;
                let target = parse_oid_hex(&target_oid, "target_oid")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let changes = githunk_git_core::load_commit_pair_files(
                    &ctx,
                    &self.cli,
                    CommitPair { base, target },
                )
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Changes(
                    changes.into_iter().map(file_change_to_wire).collect(),
                ))
            }
            RpcRequest::CommitPairFileDiff {
                repo_path,
                base_oid,
                target_oid,
                relative_path,
            } => {
                validate_repo_relative_path(&relative_path).map_err(map_path_error)?;
                let _ = parse_oid_hex(&base_oid, "base_oid")?;
                let _ = parse_oid_hex(&target_oid, "target_oid")?;
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let diff = build_commit_pair_file_diff(
                    &self.cli,
                    &ctx.work_dir,
                    &base_oid,
                    &target_oid,
                    relative_path,
                );
                Ok(RpcResponse::FileDiff(file_diff_data_to_wire(diff)))
            }
            RpcRequest::RunTerminalCommand { cwd, command } => {
                self.ensure_writable()?;
                self.ensure_terminal_allowed()?;
                let canonical_cwd = self.validate_and_canonicalize_dir(&cwd)?;
                let output = terminal::run_terminal_command(
                    self.config.allowed_root.as_deref(),
                    &canonical_cwd,
                    &command,
                )?;
                Ok(RpcResponse::TerminalOutput(output))
            }
            RpcRequest::ListReflog { repo_path, limit } => {
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let clamped = (limit as usize).clamp(1, 500);
                let entries = githunk_git_core::load_reflog(&ctx, &self.cli, clamped)
                    .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::Reflog(
                    entries.into_iter().map(reflog_entry_to_wire).collect(),
                ))
            }
            RpcRequest::LoadHistory {
                repo_path,
                known_head,
                limit,
                visibility,
                first_page_fast,
            } => {
                let ctx = self.resolve_allowed_repo(&repo_path)?;
                let vis = history_visibility_from_wire(&visibility);
                let history = if first_page_fast
                    && let (Some(head), Some(lim)) = (known_head, limit)
                {
                    githunk_git_core::load_history_first_page_fast(
                        &ctx,
                        &self.cli,
                        head,
                        lim as usize,
                        &vis,
                    )
                } else {
                    match (known_head, limit) {
                        (Some(head), Some(lim)) => githunk_git_core::load_history_page_at_head(
                            &ctx,
                            &self.cli,
                            head,
                            lim as usize,
                            &vis,
                        ),
                        (None, Some(lim)) => githunk_git_core::load_history_page_with_visibility(
                            &ctx,
                            &self.cli,
                            lim as usize,
                            &vis,
                        ),
                        (Some(head), None) => {
                            githunk_git_core::load_history_at_head_with_visibility(
                                &ctx, &self.cli, head, &vis,
                            )
                        }
                        (None, None) => {
                            githunk_git_core::load_history_with_visibility(&ctx, &self.cli, &vis)
                        }
                    }
                }
                .map_err(|e| RpcError::new(RpcErrorCode::GitError, e.to_string()))?;
                Ok(RpcResponse::CommitHistory(commit_history_to_wire(history)))
            }
            other => self.dispatch_full_parity(other),
        }
    }
}
