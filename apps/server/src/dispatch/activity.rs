use super::*;

impl ServerState {
    pub(super) fn dispatch_activity_and_storage(
        &self,
        request: RpcRequest,
    ) -> Result<RpcResponse, RpcError> {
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
                        let arc_latest = {
                            let mut lru = self
                                .line_stats_lru
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            let mut latest =
                                (*lru.get_or_load(&cache_dir, &ctx.common_dir)).clone();
                            latest.extend(scanned);
                            let arc_latest = Arc::new(latest);
                            lru.insert(ctx.common_dir.clone(), Arc::clone(&arc_latest));
                            arc_latest
                        };
                        if !self.config.read_only {
                            let _ = crate::storage::save_line_stats_cache(
                                &cache_dir,
                                &ctx.common_dir,
                                &arc_latest,
                            );
                        }
                        cached = arc_latest;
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
                    let arc_cached = {
                        let mut lru = self
                            .line_stats_lru
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        let mut cached = (*lru.get_or_load(&cache_dir, &ctx.common_dir)).clone();
                        cached.extend(map.iter().map(|(&oid, &stats)| (oid, stats)));
                        let arc_cached = Arc::new(cached);
                        lru.insert(ctx.common_dir.clone(), Arc::clone(&arc_cached));
                        arc_cached
                    };
                    let _ = crate::storage::save_line_stats_cache(
                        &cache_dir,
                        &ctx.common_dir,
                        &arc_cached,
                    );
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
}
