use super::*;

impl AppShell {
    pub(super) fn load_single_file_into_multi_file_diff(
        &mut self,
        key: (u64, PathBuf, MultiFileDiffScope),
        state: Entity<DiffState>,
        change: FileChange,
        target_path_str: String,
        canonical_order: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.repository_tab(key.0, cx) else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((context, generation)) = tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|s| (s.context.clone(), tab.read(cx).generation))
        else {
            return;
        };
        let (id, worktree, scope) = key.clone();
        let inline_unit = self.file_tree_diff.diff_inline_mode.to_inline_unit();
        let cancel = self.tab_cancel_token(id);
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let synthetic_target = synthetic_multi_file_target(&scope);
            let single = [change];
            let result = match &scope {
                MultiFileDiffScope::Worktree { staged } => {
                    load_worktree_changes_diff(
                        Rc::clone(&bundle.read),
                        cx.background_executor(),
                        &context,
                        &synthetic_target,
                        &single,
                        *staged,
                    )
                    .await
                }
                MultiFileDiffScope::Commit(oid) => {
                    load_commit_changes_diff(
                        Rc::clone(&bundle.read),
                        cx.background_executor(),
                        &context,
                        oid,
                        &synthetic_target,
                        &single,
                    )
                    .await
                }
                MultiFileDiffScope::Comparison(comparison) => {
                    load_comparison_changes_diff(
                        Rc::clone(&bundle.read),
                        cx.background_executor(),
                        &context,
                        *comparison,
                        Path::new("__all__"),
                        &single,
                    )
                    .await
                }
            };
            if cancel.is_cancelled() {
                return;
            }
            let result = match result {
                Ok((diff, mut files)) if !files.is_empty() => {
                    let files = run_on_compute_pool(cx.background_executor(), move || {
                        for file in &mut files {
                            file.recompute_inline_highlights(inline_unit);
                        }
                        files
                    })
                    .await;
                    Ok((diff, files))
                }
                other => other,
            };
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                if current.read(cx).generation != generation
                    || current.read(cx).active_worktree != worktree
                {
                    return;
                }
                if !app
                    .file_tree_diff
                    .multi_file_diff_states
                    .peek(&key)
                    .is_some_and(|cached| *cached == state)
                {
                    return;
                }
                match result {
                    Ok((diff, files)) => {
                        let new_files: Vec<DiffFile> = files
                            .into_iter()
                            .filter(|f| state.read(cx).document().file(&f.path).is_none())
                            .collect();
                        if !new_files.is_empty() {
                            state.update(cx, |s, cx| {
                                s.append_files_ordered(new_files, &canonical_order, cx);
                            });
                            let ov = if !diff.full_patch.is_empty() {
                                diff.full_patch.as_str()
                            } else {
                                diff.patch.as_str()
                            };
                            if let Some(existing) =
                                app.file_tree_diff.multi_file_diffs.peek(&key).cloned()
                            {
                                let merged = merge_combined_diff_patch(&existing, &diff, ov);
                                app.file_tree_diff.multi_file_diffs.put(key.clone(), merged);
                            }
                        }
                        if app
                            .file_tree_diff
                            .multi_file_pending_scroll
                            .as_ref()
                            .is_some_and(|(k, p)| *k == key && p == &target_path_str)
                            && state.update(cx, |s, cx| {
                                s.scroll_to_file_first_change(&target_path_str, cx)
                            })
                        {
                            app.file_tree_diff.multi_file_pending_scroll = None;
                        }
                        cx.notify();
                    }
                    Err(err) => {
                        if app
                            .file_tree_diff
                            .multi_file_pending_scroll
                            .as_ref()
                            .is_some_and(|(k, p)| *k == key && p == &target_path_str)
                        {
                            app.file_tree_diff.multi_file_pending_scroll = None;
                        }
                        current.update(cx, |tab, cx| {
                            tab.error = Some(err);
                            cx.notify();
                        });
                    }
                }
            });
        })
        .detach();
    }

    pub fn load_active_multi_file_diff(&mut self, cx: &mut Context<Self>) {
        self.load_active_multi_file_diff_inner(true, None, cx);
    }

    pub(super) fn load_active_multi_file_diff_with_anchor(
        &mut self,
        viewport_anchor: Option<githunk_diff::DiffViewportAnchor>,
        cx: &mut Context<Self>,
    ) {
        self.load_active_multi_file_diff_inner(true, viewport_anchor, cx);
    }

    pub(crate) fn load_active_multi_file_diff_without_scroll(&mut self, cx: &mut Context<Self>) {
        self.load_active_multi_file_diff_inner(false, None, cx);
    }

    fn load_active_multi_file_diff_inner(
        &mut self,
        scroll_if_cached: bool,
        viewport_anchor: Option<githunk_diff::DiffViewportAnchor>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, worktree, scope, changes)) = self.active_multi_file_scope(cx) else {
            return;
        };
        if changes.len() <= 1 {
            return;
        }
        let key = (id, worktree.clone(), scope.clone());
        let selected_path_buf = tab
            .read(cx)
            .active_diff_target()
            .map(|t| t.path().to_path_buf());
        let selected_path = selected_path_buf.as_deref().map(normalize_multi_file_path);
        if let Some(state) = self
            .file_tree_diff
            .multi_file_diff_states
            .get_mut(&key)
            .cloned()
        {
            if !state.read(cx).files().is_empty() {
                self.apply_diff_state_preferences(&state, None, "", cx);
                let restored = viewport_anchor.as_ref().is_some_and(|anchor| {
                    state.update(cx, |s, cx| s.restore_viewport_anchor(anchor, cx))
                });
                if !restored
                    && scroll_if_cached
                    && let Some(sel_buf) = selected_path_buf.as_deref()
                {
                    let _ = self.try_scroll_multi_file_to_path(sel_buf, cx);
                }
                cx.notify();
                return;
            }
            if self
                .file_tree_diff
                .multi_file_loading
                .as_ref()
                .is_some_and(|(k, _, _)| *k == key)
            {
                if scroll_if_cached {
                    self.file_tree_diff.multi_file_pending_scroll = selected_path.map(|p| (key, p));
                }
                return;
            }
        }
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((context, generation)) = tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|s| (s.context.clone(), tab.read(cx).generation))
        else {
            return;
        };
        let canonical_order: Vec<String> = changes
            .iter()
            .map(|c| normalize_multi_file_path(&c.path))
            .collect();
        let mut preload_changes: Vec<FileChange> = changes
            .iter()
            .take(MAX_MULTI_FILE_DIFF_FILES)
            .cloned()
            .collect();
        if let Some(sel) = selected_path_buf.as_deref()
            && let Some(pos) = changes.iter().position(|c| c.path == sel)
            && pos >= MAX_MULTI_FILE_DIFF_FILES
            && let Some(last) = preload_changes.last_mut()
        {
            *last = changes[pos].clone();
        }
        // Prioritize the currently selected file so the first batch renders it immediately,
        // while `canonical_order` preserves the exact left-sidebar Tree/List order as batches arrive.
        let mut ordered_changes = preload_changes;
        if let Some(sel) = selected_path_buf.as_deref()
            && let Some(pos) = ordered_changes.iter().position(|c| c.path == sel)
            && pos > 0
        {
            let first = ordered_changes.remove(pos);
            ordered_changes.insert(0, first);
        }
        let total = ordered_changes.len();
        self.file_tree_diff.multi_file_pending_scroll =
            selected_path.clone().map(|p| (key.clone(), p));

        let mode = self.file_tree_diff.diff_mode;
        let state = cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(mode));
        self.subscribe_diff_state(&state, cx);
        self.file_tree_diff
            .multi_file_diff_states
            .put(key.clone(), state.clone());

        // Seed immediately if the active single-file diff is already loaded in memory.
        let mut remaining_changes = ordered_changes;
        let mut loaded_count = 0usize;
        let mut seeded_any = false;
        let mut accumulated_added = 0u32;
        let mut accumulated_removed = 0u32;
        let mut accumulated_patch = String::new();
        let mut accumulated_full_patch = String::new();
        if let Some(sel_buf) = selected_path_buf.as_deref()
            && let Some(sel_str) = selected_path.as_deref()
        {
            let existing_files = {
                let single_state = match &scope {
                    MultiFileDiffScope::Comparison(comp) => {
                        self.comparison_diff_state(&tab, *comp, sel_buf, cx)
                    }
                    _ => self.diff_state(&tab, cx),
                };
                let files = single_state.read(cx).files().to_vec();
                (files.len() == 1 && files[0].path == sel_str).then_some(files)
            };
            let existing_diff = {
                let tab_ref = tab.read(cx);
                match &scope {
                    MultiFileDiffScope::Comparison(_) => tab_ref.comparison_diff().cloned(),
                    _ => tab_ref.diff().cloned(),
                }
            };
            if let (Some(seed_files), Some(seed_diff)) = (existing_files, existing_diff)
                && seed_diff.path == sel_buf
                && remaining_changes.first().is_some_and(|c| c.path == sel_buf)
            {
                let ov = if !seed_diff.full_patch.is_empty() {
                    seed_diff.full_patch.as_str()
                } else {
                    seed_diff.patch.as_str()
                };
                self.apply_diff_state_preferences(&state, Some(seed_files), ov, cx);
                // Keep file headers enabled on frame 1 so arriving batches do not
                // shift the seeded code block down by a header row.
                state.update(cx, |s, cx| s.set_show_file_headers(true, cx));
                if let Some(anchor) = viewport_anchor.as_ref()
                    && state.update(cx, |s, cx| s.restore_viewport_anchor(anchor, cx))
                {
                    self.file_tree_diff.multi_file_pending_scroll = None;
                }
                accumulated_added = seed_diff.added;
                accumulated_removed = seed_diff.removed;
                accumulated_patch.push_str(seed_diff.patch.as_str());
                accumulated_full_patch.push_str(ov);
                remaining_changes.remove(0);
                loaded_count = 1;
                seeded_any = true;
                self.file_tree_diff
                    .multi_file_diffs
                    .put(key.clone(), Arc::new(seed_diff));
            }
        }

        if remaining_changes.is_empty() {
            self.file_tree_diff.multi_file_loading = None;
            if self
                .file_tree_diff
                .multi_file_pending_scroll
                .as_ref()
                .is_some_and(|(k, _)| *k == key)
            {
                self.file_tree_diff.multi_file_pending_scroll = None;
            }
            cx.notify();
            return;
        }

        self.file_tree_diff.multi_file_loading = Some((key.clone(), loaded_count, total));
        self.file_tree_diff.multi_file_diff_generation = self
            .file_tree_diff
            .multi_file_diff_generation
            .wrapping_add(1);
        let req_gen = self.file_tree_diff.multi_file_diff_generation;
        let inline_unit = self.file_tree_diff.diff_inline_mode.to_inline_unit();
        let cancel = self.tab_cancel_token(id);
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let synthetic_target = synthetic_multi_file_target(&scope);
            let mut has_rendered_first = seeded_any;
            for batch in remaining_changes.chunks(MULTI_FILE_BATCH_SIZE) {
                if cancel.is_cancelled() {
                    let _ = app.update(cx, |app, cx| {
                        if app.file_tree_diff.multi_file_diff_generation == req_gen {
                            app.file_tree_diff.multi_file_loading = None;
                            if app
                                .file_tree_diff
                                .multi_file_pending_scroll
                                .as_ref()
                                .is_some_and(|(k, _)| *k == key)
                            {
                                app.file_tree_diff.multi_file_pending_scroll = None;
                            }
                            if !has_rendered_first {
                                app.file_tree_diff.multi_file_diff_states.pop(&key);
                            }
                            cx.notify();
                        }
                    });
                    return;
                }
                let result = match &scope {
                    MultiFileDiffScope::Worktree { staged } => {
                        load_worktree_changes_diff(
                            Rc::clone(&bundle.read),
                            cx.background_executor(),
                            &context,
                            &synthetic_target,
                            batch,
                            *staged,
                        )
                        .await
                    }
                    MultiFileDiffScope::Commit(oid) => {
                        load_commit_changes_diff(
                            Rc::clone(&bundle.read),
                            cx.background_executor(),
                            &context,
                            oid,
                            &synthetic_target,
                            batch,
                        )
                        .await
                    }
                    MultiFileDiffScope::Comparison(comparison) => {
                        load_comparison_changes_diff(
                            Rc::clone(&bundle.read),
                            cx.background_executor(),
                            &context,
                            *comparison,
                            Path::new("__all__"),
                            batch,
                        )
                        .await
                    }
                };
                if cancel.is_cancelled() {
                    let _ = app.update(cx, |app, cx| {
                        if app.file_tree_diff.multi_file_diff_generation == req_gen {
                            app.file_tree_diff.multi_file_loading = None;
                            if app
                                .file_tree_diff
                                .multi_file_pending_scroll
                                .as_ref()
                                .is_some_and(|(k, _)| *k == key)
                            {
                                app.file_tree_diff.multi_file_pending_scroll = None;
                            }
                            if !has_rendered_first {
                                app.file_tree_diff.multi_file_diff_states.pop(&key);
                            }
                            cx.notify();
                        }
                    });
                    return;
                }
                let result = match result {
                    Ok((diff, mut files)) if !files.is_empty() => {
                        let files = run_on_compute_pool(cx.background_executor(), move || {
                            for file in &mut files {
                                file.recompute_inline_highlights(inline_unit);
                            }
                            files
                        })
                        .await;
                        Ok((diff, files))
                    }
                    other => other,
                };
                let batch_len = batch.len();
                let mut should_stop = false;
                let _ = app.update(cx, |app, cx| {
                    if app.file_tree_diff.multi_file_diff_generation != req_gen {
                        should_stop = true;
                        return;
                    }
                    let Some(current) = app.repository_tab(id, cx) else {
                        app.file_tree_diff.multi_file_loading = None;
                        if !has_rendered_first {
                            app.file_tree_diff.multi_file_diff_states.pop(&key);
                        }
                        should_stop = true;
                        cx.notify();
                        return;
                    };
                    if current.read(cx).generation != generation
                        || current.read(cx).active_worktree != worktree
                    {
                        app.file_tree_diff.multi_file_loading = None;
                        if !has_rendered_first {
                            app.file_tree_diff.multi_file_diff_states.pop(&key);
                        }
                        should_stop = true;
                        cx.notify();
                        return;
                    }
                    match result {
                        Ok((diff, mut files)) => {
                            let ov = if !diff.full_patch.is_empty() {
                                diff.full_patch.as_str()
                            } else {
                                diff.patch.as_str()
                            };
                            if !diff.patch.is_empty() {
                                if !accumulated_patch.is_empty() {
                                    accumulated_patch.push('\n');
                                }
                                accumulated_patch.push_str(diff.patch.as_str());
                            }
                            if !ov.is_empty() {
                                if !accumulated_full_patch.is_empty() {
                                    accumulated_full_patch.push('\n');
                                }
                                accumulated_full_patch.push_str(ov);
                            }
                            accumulated_added += diff.added;
                            accumulated_removed += diff.removed;
                            if !files.is_empty() {
                                if !has_rendered_first {
                                    sort_diff_files_by_order(&mut files, &canonical_order);
                                    app.apply_diff_state_preferences(&state, Some(files), ov, cx);
                                    let restored = viewport_anchor.as_ref().is_some_and(|anchor| {
                                        state.update(cx, |s, cx| {
                                            s.restore_viewport_anchor(anchor, cx)
                                        })
                                    });
                                    if restored {
                                        app.file_tree_diff.multi_file_pending_scroll = None;
                                    } else {
                                        let pending = app
                                            .file_tree_diff
                                            .multi_file_pending_scroll
                                            .as_ref()
                                            .filter(|(k, _)| *k == key)
                                            .map(|(_, p)| p.clone());
                                        if let Some(pending_path) = pending {
                                            if state.update(cx, |s, cx| {
                                                s.scroll_to_file_first_change(&pending_path, cx)
                                            }) {
                                                app.file_tree_diff.multi_file_pending_scroll = None;
                                            }
                                        } else if let Some(path_str) = selected_path.as_deref() {
                                            state.update(cx, |s, cx| {
                                                s.scroll_to_file_first_change(path_str, cx);
                                            });
                                        }
                                    }
                                    has_rendered_first = true;
                                } else {
                                    state.update(cx, |s, cx| {
                                        s.append_files_ordered(files, &canonical_order, cx);
                                    });
                                    if let Some(pending_path) = app
                                        .file_tree_diff
                                        .multi_file_pending_scroll
                                        .as_ref()
                                        .filter(|(k, _)| *k == key)
                                        .map(|(_, p)| p.clone())
                                        && state.update(cx, |s, cx| {
                                            s.scroll_to_file_first_change(&pending_path, cx)
                                        })
                                    {
                                        app.file_tree_diff.multi_file_pending_scroll = None;
                                    }
                                }
                            }
                            loaded_count = (loaded_count + batch_len).min(total);
                            if has_rendered_first {
                                let combined_diff = FileDiff {
                                    path: synthetic_target.path().to_path_buf(),
                                    old_path: None,
                                    rows: Arc::new(Vec::new()),
                                    patch: Arc::new(accumulated_patch.clone()),
                                    full_patch: Arc::new(accumulated_full_patch.clone()),
                                    added: accumulated_added,
                                    removed: accumulated_removed,
                                    fingerprint: diff.fingerprint,
                                    submodule: None,
                                    image: None,
                                    binary: None,
                                    markdown_preview: None,
                                    markdown_before: None,
                                    conflict_stages: None,
                                    encoding: githunk_core::TextEncoding::Utf8,
                                    raw_before: None,
                                    raw_after: None,
                                };
                                app.file_tree_diff
                                    .multi_file_diffs
                                    .put(key.clone(), Arc::new(combined_diff));
                            }
                            app.file_tree_diff.multi_file_loading = if loaded_count < total {
                                Some((key.clone(), loaded_count, total))
                            } else {
                                None
                            };
                            cx.notify();
                        }
                        Err(err) => {
                            app.file_tree_diff.multi_file_loading = None;
                            if app
                                .file_tree_diff
                                .multi_file_pending_scroll
                                .as_ref()
                                .is_some_and(|(k, _)| *k == key)
                            {
                                app.file_tree_diff.multi_file_pending_scroll = None;
                            }
                            if !has_rendered_first {
                                app.file_tree_diff.multi_file_diff_states.pop(&key);
                            }
                            current.update(cx, |tab, cx| {
                                tab.error = Some(err);
                                cx.notify();
                            });
                            should_stop = true;
                            cx.notify();
                        }
                    }
                });
                if should_stop {
                    return;
                }
            }
            let _ = app.update(cx, |app, cx| {
                if app.file_tree_diff.multi_file_diff_generation == req_gen {
                    app.file_tree_diff.multi_file_loading = None;
                    if app
                        .file_tree_diff
                        .multi_file_pending_scroll
                        .as_ref()
                        .is_some_and(|(k, _)| *k == key)
                    {
                        app.file_tree_diff.multi_file_pending_scroll = None;
                    }
                    if !has_rendered_first {
                        app.file_tree_diff.multi_file_diff_states.pop(&key);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Refreshes an already-displayed mutable multi-file worktree diff in place.
    ///
    /// Computes the fresh file diffs off the UI thread without replacing or
    /// evicting the live `DiffState`; if every file's diff content matches what
    /// is already rendered, the refresh is a complete no-op (preserving scroll,
    /// folds, and selection). When content genuinely changed, updates the live
    /// `DiffState` in-place while preserving scroll anchor.
    pub(crate) fn refresh_active_worktree_multi_file_diff(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, worktree, scope, changes)) = self.active_multi_file_scope(cx) else {
            return;
        };
        if !matches!(
            scope,
            MultiFileDiffScope::Worktree { .. }
                | MultiFileDiffScope::Comparison(Comparison::WorkingTree { .. })
        ) {
            return;
        }
        if changes.len() <= 1 {
            return;
        }
        let key = (id, worktree.clone(), scope.clone());
        let Some(state) = self
            .file_tree_diff
            .multi_file_diff_states
            .peek(&key)
            .cloned()
            .filter(|s| !s.read(cx).files().is_empty())
        else {
            self.load_active_multi_file_diff_without_scroll(cx);
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((context, generation)) = tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|s| (s.context.clone(), tab.read(cx).generation))
        else {
            return;
        };
        let canonical_order: Vec<String> = changes
            .iter()
            .map(|c| normalize_multi_file_path(&c.path))
            .collect();
        let mut preload_changes: Vec<FileChange> = changes
            .iter()
            .take(MAX_MULTI_FILE_DIFF_FILES)
            .cloned()
            .collect();
        // Retain any on-demand files beyond the preload cap that are already
        // loaded in `state` so background refreshes never evict the file the
        // reader is viewing or falsely fail the unchanged diff check.
        if changes.len() > MAX_MULTI_FILE_DIFF_FILES {
            let loaded_paths: HashSet<String> = state
                .read(cx)
                .files()
                .iter()
                .map(|f| f.path.clone())
                .collect();
            for change in changes.iter().skip(MAX_MULTI_FILE_DIFF_FILES) {
                if loaded_paths.contains(&normalize_multi_file_path(&change.path)) {
                    preload_changes.push(change.clone());
                }
            }
        }
        self.file_tree_diff.multi_file_diff_generation = self
            .file_tree_diff
            .multi_file_diff_generation
            .wrapping_add(1);
        let req_gen = self.file_tree_diff.multi_file_diff_generation;
        let inline_unit = self.file_tree_diff.diff_inline_mode.to_inline_unit();
        let cancel = self.tab_cancel_token(id);
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let synthetic_target = synthetic_multi_file_target(&scope);
            let mut all_files: Vec<DiffFile> = Vec::with_capacity(preload_changes.len());
            let mut accumulated_added = 0u32;
            let mut accumulated_removed = 0u32;
            let mut accumulated_patch = String::new();
            let mut accumulated_full_patch = String::new();
            let mut last_fp = 0u64;
            for batch in preload_changes.chunks(MULTI_FILE_BATCH_SIZE) {
                if cancel.is_cancelled() {
                    return;
                }
                let result = match &scope {
                    MultiFileDiffScope::Worktree { staged } => {
                        load_worktree_changes_diff(
                            Rc::clone(&bundle.read),
                            cx.background_executor(),
                            &context,
                            &synthetic_target,
                            batch,
                            *staged,
                        )
                        .await
                    }
                    MultiFileDiffScope::Comparison(comparison) => {
                        load_comparison_changes_diff(
                            Rc::clone(&bundle.read),
                            cx.background_executor(),
                            &context,
                            *comparison,
                            Path::new("__all__"),
                            batch,
                        )
                        .await
                    }
                    MultiFileDiffScope::Commit(_) => return,
                };
                if cancel.is_cancelled() {
                    return;
                }
                match result {
                    Ok((diff, files)) => {
                        let ov = if !diff.full_patch.is_empty() {
                            diff.full_patch.as_str()
                        } else {
                            diff.patch.as_str()
                        };
                        if !diff.patch.is_empty() {
                            if !accumulated_patch.is_empty() {
                                accumulated_patch.push('\n');
                            }
                            accumulated_patch.push_str(diff.patch.as_str());
                        }
                        if !ov.is_empty() {
                            if !accumulated_full_patch.is_empty() {
                                accumulated_full_patch.push('\n');
                            }
                            accumulated_full_patch.push_str(ov);
                        }
                        accumulated_added += diff.added;
                        accumulated_removed += diff.removed;
                        last_fp = diff.fingerprint;
                        all_files.extend(files);
                    }
                    Err(_) => return,
                }
            }
            if cancel.is_cancelled() {
                return;
            }
            sort_diff_files_by_order(&mut all_files, &canonical_order);
            let mut should_recompute = false;
            let _ = app.update(cx, |app, cx| {
                if app.file_tree_diff.multi_file_diff_generation != req_gen {
                    return;
                }
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                if current.read(cx).generation != generation
                    || current.read(cx).active_worktree != worktree
                {
                    return;
                }
                if !app
                    .file_tree_diff
                    .multi_file_diff_states
                    .peek(&key)
                    .is_some_and(|cached| *cached == state)
                {
                    return;
                }
                let unchanged = {
                    let existing = state.read(cx).files();
                    existing.len() == all_files.len()
                        && existing
                            .iter()
                            .zip(&all_files)
                            .all(|(a, b)| a.has_same_diff_content(b))
                };
                should_recompute = !unchanged;
            });
            if !should_recompute || cancel.is_cancelled() {
                return;
            }
            let all_files = run_on_compute_pool(cx.background_executor(), move || {
                for file in &mut all_files {
                    file.recompute_inline_highlights(inline_unit);
                }
                all_files
            })
            .await;
            if cancel.is_cancelled() {
                return;
            }
            let _ = app.update(cx, |app, cx| {
                if app.file_tree_diff.multi_file_diff_generation != req_gen {
                    return;
                }
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                if current.read(cx).generation != generation
                    || current.read(cx).active_worktree != worktree
                {
                    return;
                }
                if !app
                    .file_tree_diff
                    .multi_file_diff_states
                    .peek(&key)
                    .is_some_and(|cached| *cached == state)
                {
                    return;
                }
                let combined_diff = FileDiff {
                    path: synthetic_target.path().to_path_buf(),
                    old_path: None,
                    rows: Arc::new(Vec::new()),
                    patch: Arc::new(accumulated_patch),
                    full_patch: Arc::new(accumulated_full_patch),
                    added: accumulated_added,
                    removed: accumulated_removed,
                    fingerprint: last_fp,
                    submodule: None,
                    image: None,
                    binary: None,
                    markdown_preview: None,
                    markdown_before: None,
                    conflict_stages: None,
                    encoding: githunk_core::TextEncoding::Utf8,
                    raw_before: None,
                    raw_after: None,
                };
                let ov = if !combined_diff.full_patch.is_empty() {
                    combined_diff.full_patch.as_str()
                } else {
                    combined_diff.patch.as_str()
                };
                app.apply_diff_state_preferences_preserving_scroll(&state, Some(all_files), ov, cx);
                app.file_tree_diff
                    .multi_file_diffs
                    .put(key.clone(), Arc::new(combined_diff));
                cx.notify();
            });
        })
        .detach();
    }
}
