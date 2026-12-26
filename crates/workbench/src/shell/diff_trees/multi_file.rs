use super::*;

pub(crate) const MAX_MULTI_FILE_DIFF_FILES: usize = 64;
const MULTI_FILE_BATCH_SIZE: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MultiFileDiffScope {
    Worktree { staged: bool },
    Commit([u8; 20]),
    Comparison(Comparison),
}

impl AppShell {
    pub fn active_multi_file_scope(
        &self,
        cx: &App,
    ) -> Option<(u64, PathBuf, MultiFileDiffScope, Vec<FileChange>)> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        if tab_ref.center_view() != CenterView::Diff {
            return None;
        }
        let target = tab_ref.active_diff_target()?;
        let (scope, changes) = match target {
            ActiveDiff::WorkingTree { .. } => {
                let staged = tab_ref.selected_change_is_staged();
                let changes: Vec<FileChange> = tab_ref
                    .changes()
                    .iter()
                    .filter(|c| {
                        !c.is_conflict()
                            && if staged {
                                c.staged.is_some()
                            } else {
                                c.unstaged.is_some()
                            }
                    })
                    .cloned()
                    .collect();
                (MultiFileDiffScope::Worktree { staged }, changes)
            }
            ActiveDiff::Commit { oid, .. } => {
                let changes = tab_ref.commit_files(oid).unwrap_or_default().to_vec();
                (MultiFileDiffScope::Commit(oid), changes)
            }
            ActiveDiff::Comparison { comparison, .. } => {
                let changes = tab_ref
                    .comparison_files(comparison)
                    .unwrap_or_default()
                    .to_vec();
                (MultiFileDiffScope::Comparison(comparison), changes)
            }
        };
        let tree_view = match scope {
            MultiFileDiffScope::Worktree { .. } => self.file_tree_diff.file_tree_view,
            MultiFileDiffScope::Commit(_) | MultiFileDiffScope::Comparison(_) => {
                self.file_tree_diff.commit_file_tree_view
            }
        };
        let path_refs: Vec<&Path> = changes.iter().map(|c| c.path.as_path()).collect();
        let order = githunk_file_tree::order_indices_for_file_tree_view(&path_refs, tree_view);
        let mut sorted_changes: Vec<FileChange> = order
            .into_iter()
            .filter_map(|ix| changes.get(ix).cloned())
            .collect();
        sorted_changes.truncate(MAX_MULTI_FILE_DIFF_FILES);
        Some((
            tab_ref.id,
            tab_ref.active_worktree.clone(),
            scope,
            sorted_changes,
        ))
    }

    pub fn active_multi_file_toggle_info(&self, cx: &App) -> (bool, usize) {
        let Some((_, _, _, changes)) = self.active_multi_file_scope(cx) else {
            return (false, 0);
        };
        (changes.len() > 1, changes.len())
    }

    pub fn peek_active_multi_file_diff(
        &self,
        cx: &App,
    ) -> Option<(Entity<DiffState>, Option<Arc<FileDiff>>)> {
        if !self.file_tree_diff.diff_multi_file {
            return None;
        }
        let (id, worktree, scope, changes) = self.active_multi_file_scope(cx)?;
        if changes.len() <= 1 {
            return None;
        }
        let key = (id, worktree, scope);
        let state = self.file_tree_diff.multi_file_diff_states.peek(&key)?;
        let diff = self.file_tree_diff.multi_file_diffs.peek(&key).cloned();
        Some((state.clone(), diff))
    }

    pub fn active_multi_file_loading_progress(&self, cx: &App) -> Option<(usize, usize)> {
        if !self.file_tree_diff.diff_multi_file {
            return None;
        }
        let (id, worktree, scope, _) = self.active_multi_file_scope(cx)?;
        let key = (id, worktree, scope);
        self.file_tree_diff
            .multi_file_loading
            .as_ref()
            .filter(|(k, loaded, total)| *k == key && *loaded < *total)
            .map(|(_, loaded, total)| (*loaded, *total))
    }

    pub fn toggle_diff_multi_file(&mut self, cx: &mut Context<Self>) {
        // If the persisted flag is already `true` but no multi-file diff is
        // currently active (e.g. after cache eviction or scope change), treat
        // the first click as an activation so the user never has to click twice.
        let currently_active = self.peek_active_multi_file_diff(cx).is_some();
        let next = if self.file_tree_diff.diff_multi_file && !currently_active {
            true
        } else {
            !self.file_tree_diff.diff_multi_file
        };
        self.file_tree_diff.diff_multi_file = next;
        self.settings_form.settings.diff_multi_file = next;
        self.save_settings();
        if next {
            self.load_active_multi_file_diff(cx);
        } else {
            self.file_tree_diff.multi_file_loading = None;
            if let Some(tab) = self.active_tab() {
                self.load_active_diff(tab, cx);
            }
        }
        cx.notify();
    }

    pub fn reorder_active_multi_file_diff(&mut self, cx: &mut Context<Self>) {
        if !self.file_tree_diff.diff_multi_file {
            return;
        }
        let Some((id, worktree, scope, changes)) = self.active_multi_file_scope(cx) else {
            return;
        };
        let key = (id, worktree, scope);
        let Some(state) = self
            .file_tree_diff
            .multi_file_diff_states
            .peek(&key)
            .cloned()
        else {
            return;
        };
        let canonical_order: Vec<String> = changes
            .iter()
            .map(|c| c.path.display().to_string())
            .collect();
        state.update(cx, |s, cx| {
            s.reorder_files(&canonical_order, cx);
        });
    }

    pub fn try_scroll_multi_file_to_path(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        if !self.file_tree_diff.diff_multi_file {
            return false;
        }
        let Some((id, worktree, scope, changes)) = self.active_multi_file_scope(cx) else {
            return false;
        };
        if changes.len() <= 1 {
            return false;
        }
        let key = (id, worktree, scope);
        let Some(state) = self.file_tree_diff.multi_file_diff_states.get_mut(&key) else {
            return false;
        };
        let state = state.clone();
        let path_str = path.display().to_string();
        state.update(cx, |s, cx| s.scroll_to_file(&path_str, cx))
    }

    pub fn load_active_multi_file_diff(&mut self, cx: &mut Context<Self>) {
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
        let selected_path = selected_path_buf.as_ref().map(|p| p.display().to_string());
        if let Some(state) = self.file_tree_diff.multi_file_diff_states.get_mut(&key) {
            let state = state.clone();
            if !state.read(cx).files().is_empty() {
                if let Some(path_str) = selected_path.as_deref() {
                    state.update(cx, |s, cx| {
                        s.scroll_to_file(path_str, cx);
                    });
                }
                cx.notify();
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
            .map(|c| c.path.display().to_string())
            .collect();
        // Prioritize the currently selected file so the first batch renders it immediately,
        // while `canonical_order` preserves the exact left-sidebar Tree/List order as batches arrive.
        let mut ordered_changes = changes;
        if let Some(sel) = selected_path_buf.as_deref()
            && let Some(pos) = ordered_changes.iter().position(|c| c.path == sel)
            && pos > 0
        {
            let first = ordered_changes.remove(pos);
            ordered_changes.insert(0, first);
        }
        let total = ordered_changes.len();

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
            let synthetic_target = match &scope {
                MultiFileDiffScope::Worktree { .. } => ActiveDiff::WorkingTree {
                    path: PathBuf::from("__all__"),
                },
                MultiFileDiffScope::Commit(oid) => ActiveDiff::Commit {
                    oid: *oid,
                    path: PathBuf::from("__all__"),
                },
                MultiFileDiffScope::Comparison(comparison) => ActiveDiff::Comparison {
                    comparison: *comparison,
                    path: PathBuf::from("__all__"),
                },
            };
            let mut has_rendered_first = seeded_any;
            for batch in remaining_changes.chunks(MULTI_FILE_BATCH_SIZE) {
                if cancel.is_cancelled() {
                    let _ = app.update(cx, |app, cx| {
                        if app.file_tree_diff.multi_file_diff_generation == req_gen {
                            app.file_tree_diff.multi_file_loading = None;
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
                        let files = cx
                            .background_executor()
                            .spawn(async move {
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
                            if !files.is_empty() {
                                if !has_rendered_first {
                                    app.apply_diff_state_preferences(&state, Some(files), ov, cx);
                                    if let Some(path_str) = selected_path.as_deref() {
                                        state.update(cx, |s, cx| {
                                            s.scroll_to_file(path_str, cx);
                                        });
                                    }
                                    has_rendered_first = true;
                                } else {
                                    state.update(cx, |s, cx| {
                                        s.append_files_ordered(files, &canonical_order, cx);
                                    });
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
                    if !has_rendered_first {
                        app.file_tree_diff.multi_file_diff_states.pop(&key);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn sync_inspector_selection_from_multi_file(
        &mut self,
        path_str: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((_, _, scope, _)) = self.active_multi_file_scope(cx) else {
            return;
        };
        let target_path = PathBuf::from(path_str);
        // Update tab selection BEFORE updating TreeState so tree observers see
        // `already_selected == true` and never loop back into reloading diffs.
        match scope {
            MultiFileDiffScope::Worktree { staged } => {
                let already = tab.read(cx).selected_path() == Some(target_path.as_path())
                    && tab.read(cx).selected_change_is_staged() == staged;
                if already {
                    return;
                }
                tab.update(cx, |tab, _| {
                    if staged {
                        tab.select_staged(target_path.clone());
                    } else {
                        tab.select(target_path.clone());
                    }
                });
                let item_id = ui::selected_file_id_for_section(&target_path, staged);
                let tree = if staged {
                    self.file_tree_diff.staged_file_tree.clone()
                } else {
                    self.file_tree_diff.unstaged_file_tree.clone()
                };
                tree.update(cx, |tree, cx| {
                    if let Some(ix) = tree.index_of(&item_id) {
                        tree.set_selected_index(Some(ix), cx);
                    }
                });
            }
            MultiFileDiffScope::Commit(_) => {
                if tab.read(cx).selected_commit_path() == Some(target_path.as_path()) {
                    return;
                }
                tab.update(cx, |tab, _| tab.select_commit_path(target_path.clone()));
                let item_id = ui::selected_tree_item_id(&target_path, false);
                self.file_tree_diff.commit_file_tree.update(cx, |tree, cx| {
                    if let Some(ix) = tree.index_of(&item_id) {
                        tree.set_selected_index(Some(ix), cx);
                    }
                });
            }
            MultiFileDiffScope::Comparison(_) => {
                if tab.read(cx).comparison_selected_path() == Some(target_path.as_path()) {
                    return;
                }
                tab.update(cx, |tab, _| tab.select_comparison_path(target_path.clone()));
                let item_id = ui::selected_tree_item_id(&target_path, false);
                self.file_tree_diff
                    .comparison_file_tree
                    .update(cx, |tree, cx| {
                        if let Some(ix) = tree.index_of(&item_id) {
                            tree.set_selected_index(Some(ix), cx);
                        }
                    });
            }
        }
    }
}
