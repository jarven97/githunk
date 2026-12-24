use super::*;

pub(crate) const MAX_MULTI_FILE_DIFF_FILES: usize = 64;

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
        let (scope, mut changes) = match target {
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
        changes.truncate(MAX_MULTI_FILE_DIFF_FILES);
        Some((tab_ref.id, tab_ref.active_worktree.clone(), scope, changes))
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

    pub fn toggle_diff_multi_file(&mut self, cx: &mut Context<Self>) {
        let next = !self.file_tree_diff.diff_multi_file;
        self.file_tree_diff.diff_multi_file = next;
        if next {
            self.load_active_multi_file_diff(cx);
        } else if let Some(tab) = self.active_tab() {
            self.load_active_diff(tab, cx);
        }
        cx.notify();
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
        let selected_path = tab
            .read(cx)
            .active_diff_target()
            .map(|t| t.path().display().to_string());
        if let Some(state) = self.file_tree_diff.multi_file_diff_states.get_mut(&key) {
            let state = state.clone();
            if let Some(path_str) = selected_path.as_deref() {
                state.update(cx, |s, cx| {
                    s.scroll_to_file(path_str, cx);
                });
            }
            cx.notify();
            return;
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
        let mode = self.file_tree_diff.diff_mode;
        let state = cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(mode));
        self.subscribe_diff_state(&state, cx);
        self.file_tree_diff
            .multi_file_diff_states
            .put(key.clone(), state.clone());

        self.file_tree_diff.multi_file_diff_generation = self
            .file_tree_diff
            .multi_file_diff_generation
            .wrapping_add(1);
        let req_gen = self.file_tree_diff.multi_file_diff_generation;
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
            let result = match &scope {
                MultiFileDiffScope::Worktree { staged } => {
                    load_worktree_changes_diff(
                        Rc::clone(&bundle.read),
                        &context,
                        &synthetic_target,
                        &changes,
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
                        &changes,
                    )
                    .await
                }
                MultiFileDiffScope::Comparison(comparison) => {
                    load_comparison_changes_diff(
                        Rc::clone(&bundle.read),
                        &context,
                        *comparison,
                        Path::new("__all__"),
                        &changes,
                    )
                    .await
                }
            };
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
                if let Ok((diff, files)) = result {
                    let overview_patch = if !diff.full_patch.is_empty() {
                        diff.full_patch.as_str()
                    } else {
                        diff.patch.as_str()
                    };
                    app.apply_diff_state_preferences(&state, Some(files), overview_patch, cx);
                    if let Some(path_str) = selected_path.as_deref() {
                        state.update(cx, |s, cx| {
                            s.scroll_to_file(path_str, cx);
                        });
                    }
                    app.file_tree_diff.multi_file_diffs.put(key, Arc::new(diff));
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
