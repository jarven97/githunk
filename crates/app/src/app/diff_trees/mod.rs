use super::*;

mod blame_and_history;
mod code_search;
mod conflict_and_preview;
mod helpers;
mod repo_ops;

pub(crate) use helpers::*;

/// Replaces a `TreeState`'s items while preserving its vertical/horizontal
/// scroll offset so expanding, collapsing, or refreshing folders never yanks
/// the viewport back to the top.
pub(super) fn set_tree_items_preserving_scroll(
    tree: &mut TreeState,
    items: Vec<gpui_kit::component::tree::TreeItem>,
    cx: &mut Context<TreeState>,
) {
    let saved_offset = tree.scroll_handle().0.borrow().base_handle.offset();
    tree.set_items(items, cx);
    tree.scroll_handle()
        .0
        .borrow()
        .base_handle
        .set_offset(saved_offset);
}

impl GitHunk {
    pub(crate) fn load_active_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        match tab.read(cx).active_diff_target() {
            Some(ActiveDiff::Worktree { .. }) => self.load_diff(tab, cx),
            Some(ActiveDiff::Commit { .. }) => self.load_commit_diff(tab, cx),
            Some(ActiveDiff::Comparison { comparison, .. }) => {
                self.load_comparison_files(tab.clone(), comparison, cx);
                self.load_comparison_diff(tab, cx);
            }
            None => {}
        }
    }

    pub(crate) fn load_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some((id, context, target, changes, staged, generation, worktree, diff_generation)) =
            tab.update(cx, |tab, _| {
                let target = match tab.active_diff_target()? {
                    ActiveDiff::Worktree { path } => ActiveDiff::Worktree { path },
                    _ => return None,
                };
                let changes = tab.selected_changes();
                if changes.is_empty() {
                    return None;
                }
                let staged = tab.selected_change_is_staged();
                let context = tab.snapshot.as_ref()?.context.clone();
                let diff_generation = tab.begin_diff_load(target.clone())?;
                Some((
                    tab.id,
                    context,
                    target,
                    changes,
                    staged,
                    tab.generation,
                    tab.active_worktree.clone(),
                    diff_generation,
                ))
            })
        else {
            return;
        };
        let started = Instant::now();
        let diff_kind = match &target {
            ActiveDiff::Worktree { path } => format!("worktree:{}", path.display()),
            ActiveDiff::Commit { oid, path } => {
                format!(
                    "commit:{} path={}",
                    githunk_git_core::oid_hex(oid),
                    path.display()
                )
            }
            ActiveDiff::Comparison { .. } => "comparison".to_string(),
        };
        let cancel = self.tab_cancel_token(id);
        let slot = self.git_slots.active_diff.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let target_for_load = target.clone();
            let cancel_worker = cancel.clone();
            let Some(Some(result)) = run_git_latest(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                &slot,
                move || {
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    let result =
                        load_worktree_changes_diff(&context, &target_for_load, &changes, staged);
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    Some(result)
                },
            )
            .await
            else {
                app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, _| tab.finish_diff_load(&target, diff_generation));
                    }
                });
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                if cancel.is_cancelled() {
                    current.update(cx, |tab, _| tab.finish_diff_load(&target, diff_generation));
                    return;
                }
                app.finish_diff_load_timed(
                    current,
                    target,
                    generation,
                    worktree,
                    diff_generation,
                    result,
                    Some((diff_kind, started)),
                    cx,
                );
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_diff_load_timed(
        &mut self,
        current: Entity<RepoTab>,
        target: ActiveDiff,
        generation: u64,
        worktree: PathBuf,
        diff_generation: u64,
        result: Result<(FileDiff, Vec<DiffFile>), String>,
        timing: Option<(String, Instant)>,
        cx: &mut Context<Self>,
    ) {
        let accepted = current.read(cx).snapshot.is_some()
            && current.read(cx).generation == generation
            && current.read(cx).active_worktree == worktree
            && current
                .read(cx)
                .accepts_diff_result(target.clone(), diff_generation);
        current.update(cx, |tab, _| tab.finish_diff_load(&target, diff_generation));
        if !accepted {
            return;
        }
        match result {
            Ok((diff, files)) => {
                if let Some((diff_kind, started)) = timing {
                    app_log::timed(
                        "diff",
                        "load-diff",
                        format!("{diff_kind} (files={})", files.len()),
                        started,
                    );
                }
                let state = self.diff_state_for_target(&current, &target, cx);
                let unchanged_diff = !state.read(cx).files().is_empty()
                    && current
                        .read(cx)
                        .diff_for(&target)
                        .is_some_and(|existing| existing.is_equivalent_to(&diff));
                if !unchanged_diff {
                    let overview_patch = if !diff.full_patch.is_empty() {
                        diff.full_patch.as_str()
                    } else {
                        diff.patch.as_str()
                    };
                    self.apply_diff_state_preferences(&state, Some(files), overview_patch, cx);
                    current.update(cx, |tab, cx| {
                        tab.apply_diff(target, diff);
                        cx.notify();
                    });
                }
            }
            Err(error) => {
                if let Some((diff_kind, started)) = timing {
                    app_log::timed_level(
                        app_log::AppLogLevel::Error,
                        "diff",
                        "load-diff",
                        format!("{diff_kind}: {error}"),
                        started,
                    );
                }
                current.update(cx, |tab, cx| {
                    tab.clear_diff();
                    tab.error = Some(error);
                    cx.notify();
                });
            }
        }
    }

    pub(crate) fn select_comparison_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.reset_blame_view();
        self.reset_code_pointer_state();
        self.review.active_popover = None;
        self.review.pending_jump_popover = None;
        self.file_tree_diff.file_history_range = None;
        self.file_tree_diff.file_history_expanded_oid = None;
        let Some(tab) = self.active_tab() else {
            return;
        };
        tab.update(cx, |tab, cx| {
            tab.select_comparison_path(path);
            tab.error = None;
            cx.notify();
        });
        self.sync_commit_file_tree(cx);
        self.load_comparison_diff(tab, cx);
        cx.notify();
    }

    pub(crate) fn load_comparison_files(
        &mut self,
        tab: Entity<RepoTab>,
        target: Comparison,
        cx: &mut Context<Self>,
    ) {
        let current = tab.read(cx);
        let request_key = current
            .snapshot
            .as_ref()
            .map(|snapshot| (current.id, snapshot.context.work_dir.clone(), target));
        if request_key
            .as_ref()
            .is_some_and(|key| self.file_tree_diff.comparison_file_requests.contains(key))
        {
            return;
        }
        let Some((id, context, generation, worktree)) = tab.update(cx, |tab, _| {
            let context = tab.snapshot.as_ref()?.context.clone();
            if !tab.begin_comparison_files_load(target) {
                return None;
            }
            Some((tab.id, context, tab.generation, tab.active_worktree.clone()))
        }) else {
            return;
        };
        let request_key = (id, worktree.clone(), target);
        self.file_tree_diff
            .comparison_file_requests
            .insert(request_key.clone());
        let cli = self.cli.clone();
        let slot = self.git_slots.comparison_files.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_latest(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                &slot,
                move || match target {
                    Comparison::Commits(pair) => load_commit_pair_files(&context, &cli, pair),
                    Comparison::Worktree { oid } => {
                        githunk_git_core::commit_worktree_files(&context, &cli, oid)
                    }
                },
            )
            .await
            else {
                app.update(cx, |app, cx| {
                    app.file_tree_diff
                        .comparison_file_requests
                        .remove(&request_key);
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, _| {
                            if tab.generation == generation && tab.active_worktree == worktree {
                                tab.finish_comparison_files_load(&worktree, target);
                            }
                        });
                    }
                });
                return;
            };
            app.update(cx, |app, cx| {
                app.file_tree_diff
                    .comparison_file_requests
                    .remove(&request_key);
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                app.finish_comparison_files_load(current, worktree, target, generation, result, cx);
            });
        })
        .detach();
    }

    pub(crate) fn finish_comparison_files_load(
        &mut self,
        current: Entity<RepoTab>,
        worktree: PathBuf,
        target: Comparison,
        generation: u64,
        result: Result<Vec<githunk_git_core::FileChange>, githunk_git_core::HistoryError>,
        cx: &mut Context<Self>,
    ) {
        let worktree_refresh = matches!(target, Comparison::Worktree { .. }) && result.is_ok();
        let tab_id = current.read(cx).id;
        let accepted = current.update(cx, |tab, cx| {
            tab.finish_comparison_files_load(&worktree, target);
            let accepted = tab.generation == generation && tab.active_worktree == worktree;
            if accepted {
                match result {
                    Ok(files) => tab.apply_comparison_files(target, files),
                    Err(error) => tab.error = Some(error.to_string()),
                }
                cx.notify();
            }
            accepted
        });
        if accepted && worktree_refresh {
            retain_cached(&mut self.file_tree_diff.comparison_diff_states, |key| {
                key.0 != tab_id || key.1 != worktree || key.3 != target
            });
            retain_cached(&mut self.file_tree_diff.comparison_diffs, |key| {
                key.0 != tab_id || key.1 != worktree || key.3 != target
            });
        }
        self.sync_commit_file_tree(cx);
        if current.read(cx).comparison_target() == Some(target) {
            if !accepted {
                self.load_comparison_files(current.clone(), target, cx);
            }
            self.load_comparison_diff(current, cx);
        }
    }

    pub(crate) fn load_comparison_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some((id, context, target, path, changes, generation, worktree)) =
            tab.update(cx, |tab, _| {
                tab.select_comparison_preview_path();
                let context = tab.snapshot.as_ref()?.context.clone();
                let target = tab.comparison_target()?;
                let path = tab.comparison_selected_path()?.to_path_buf();
                let changes = tab.comparison_changes(target, &path);
                if changes.is_empty() {
                    return None;
                }
                Some((
                    tab.id,
                    context,
                    target,
                    path,
                    changes,
                    tab.generation,
                    tab.active_worktree.clone(),
                ))
            })
        else {
            return;
        };
        self.sync_commit_file_tree(cx);
        let diff_key = (id, worktree.clone(), path.clone(), target);
        if let (Some(state), Some(diff)) = (
            self.file_tree_diff
                .comparison_diff_states
                .get_mut(&diff_key),
            self.file_tree_diff.comparison_diffs.get_mut(&diff_key),
        ) && !state.read(cx).files().is_empty()
        {
            let state = state.clone();
            let diff = diff.clone();
            let overview_patch = if !diff.full_patch.is_empty() {
                Arc::clone(&diff.full_patch)
            } else {
                Arc::clone(&diff.patch)
            };
            tab.update(cx, |tab, cx| {
                tab.apply_comparison_diff(target, diff);
                cx.notify();
            });
            self.apply_diff_state_preferences(&state, None, &overview_patch, cx);
            cx.notify();
            return;
        }
        let Some(diff_generation) =
            tab.update(cx, |tab, _| tab.begin_comparison_diff_load(target, &path))
        else {
            return;
        };
        let started = Instant::now();
        let diff_kind = format!("comparison path={}", path.display());
        let cancel = self.tab_cancel_token(id);
        let slot = self.git_slots.comparison_diff.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let changes_for_load = changes.clone();
            let path_for_load = path.clone();
            let cancel_worker = cancel.clone();
            let Some(Some(result)) = run_git_latest(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                &slot,
                move || {
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    let result = load_comparison_changes_diff(
                        &context,
                        target,
                        &path_for_load,
                        &changes_for_load,
                    );
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    Some(result)
                },
            )
            .await
            else {
                app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, _| {
                            tab.finish_comparison_diff_load(target, &path, diff_generation);
                        });
                    }
                });
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let accepted = !cancel.is_cancelled()
                    && current.read(cx).snapshot.is_some()
                    && current.read(cx).generation == generation
                    && current.read(cx).active_worktree == worktree
                    && current.read(cx).accepts_comparison_diff_result(
                        target,
                        &path,
                        diff_generation,
                    );
                current.update(cx, |tab, _| {
                    tab.finish_comparison_diff_load(target, &path, diff_generation);
                });
                if !accepted {
                    return;
                }
                match result {
                    Ok((diff, files)) => {
                        app_log::timed(
                            "diff",
                            "load-comparison-diff",
                            format!("{diff_kind} (files={})", files.len()),
                            started,
                        );
                        let diff = Arc::new(diff);
                        let mode = app.file_tree_diff.diff_mode;
                        let state = if let Some(state) =
                            app.file_tree_diff.comparison_diff_states.get_mut(&diff_key)
                        {
                            state.clone()
                        } else {
                            let state = cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(mode));
                            app.subscribe_diff_state(&state, cx);
                            app.file_tree_diff
                                .comparison_diff_states
                                .put(diff_key.clone(), state.clone());
                            state
                        };
                        let overview_patch = if !diff.full_patch.is_empty() {
                            diff.full_patch.as_str()
                        } else {
                            diff.patch.as_str()
                        };
                        app.apply_diff_state_preferences(&state, Some(files), overview_patch, cx);
                        app.file_tree_diff
                            .comparison_diffs
                            .put(diff_key, diff.clone());
                        current.update(cx, |tab, cx| {
                            tab.apply_comparison_diff(target, diff);
                            cx.notify();
                        });
                    }
                    Err(error) => {
                        current.update(cx, |tab, cx| {
                            tab.error = Some(error);
                            tab.clear_comparison_diff();
                            cx.notify();
                        });
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn select_commit_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.reset_blame_view();
        self.reset_code_pointer_state();
        self.review.active_popover = None;
        self.review.pending_jump_popover = None;
        self.file_tree_diff.file_history_range = None;
        self.file_tree_diff.file_history_expanded_oid = None;
        let Some(tab) = self.active_tab() else {
            return;
        };
        tab.update(cx, |tab, cx| {
            tab.select_commit_path(path);
            tab.error = None;
            cx.notify();
        });
        self.load_commit_diff(tab, cx);
        cx.notify();
    }

    pub(crate) fn load_commit_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some((id, context, target, changes, oid, generation, worktree, diff_generation)) = tab
            .update(cx, |tab, _| {
                let commit_oid = tab.diff_commit()?;
                let target = match tab.active_diff_target()? {
                    ActiveDiff::Commit { oid, path } => ActiveDiff::Commit { oid, path },
                    _ => return None,
                };
                let ActiveDiff::Commit { oid: _, path } = &target else {
                    return None;
                };
                let context = tab.snapshot.as_ref()?.context.clone();
                let changes = tab.commit_changes(commit_oid, path);
                if changes.is_empty() {
                    return None;
                }
                let diff_generation = tab.begin_diff_load(target.clone())?;
                Some((
                    tab.id,
                    context,
                    target,
                    changes,
                    commit_oid,
                    tab.generation,
                    tab.active_worktree.clone(),
                    diff_generation,
                ))
            })
        else {
            return;
        };
        let started = Instant::now();
        let diff_kind = format!(
            "commit:{} path={}",
            githunk_git_core::oid_hex(&oid),
            target.path().display()
        );
        let cancel = self.tab_cancel_token(id);
        let slot = self.git_slots.active_diff.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let changes_for_load = changes.clone();
            let target_for_load = target.clone();
            let cancel_worker = cancel.clone();
            let Some(Some(result)) = run_git_latest(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                &slot,
                move || {
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    let result = load_commit_changes_diff(
                        &context,
                        &oid,
                        &target_for_load,
                        &changes_for_load,
                    );
                    if cancel_worker.is_cancelled() {
                        return None;
                    }
                    Some(result)
                },
            )
            .await
            else {
                app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, _| tab.finish_diff_load(&target, diff_generation));
                    }
                });
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                if cancel.is_cancelled() {
                    current.update(cx, |tab, _| tab.finish_diff_load(&target, diff_generation));
                    return;
                }
                app.finish_diff_load_timed(
                    current,
                    target,
                    generation,
                    worktree,
                    diff_generation,
                    result,
                    Some((diff_kind, started)),
                    cx,
                );
            });
        })
        .detach();
    }

    pub(crate) fn load_commit_files(
        &mut self,
        tab: Entity<RepoTab>,
        oid: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        let Some((id, context, generation, worktree)) = tab.update(cx, |tab, _| {
            let context = tab.snapshot.as_ref()?.context.clone();
            if !tab.begin_commit_files_load(oid) {
                return None;
            }
            Some((tab.id, context, tab.generation, tab.active_worktree.clone()))
        }) else {
            return;
        };
        let cli = self.cli.clone();
        let slot = self.git_slots.commit_files.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_latest(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                &slot,
                move || load_commit_files(&context, &cli, oid),
            )
            .await
            else {
                app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, _| tab.finish_commit_files_load(oid));
                    }
                });
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let accepted = current.update(cx, |tab, cx| {
                    if tab.generation == generation && tab.active_worktree == worktree {
                        match result {
                            Ok(files) => tab.apply_commit_files(oid, files),
                            Err(error) => {
                                tab.finish_commit_files_load(oid);
                                tab.error = Some(error.to_string());
                            }
                        }
                        cx.notify();
                        true
                    } else {
                        false
                    }
                });
                if accepted {
                    app.sync_commit_file_tree(cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn refresh_changed_files_all_expanded(&mut self, cx: &App) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let changes = tab.read(cx).changes();
        let all_expanded = if self.file_tree_diff.file_tree_view == ui::FileTreeView::Tree {
            let idx = &self.file_tree_diff.changed_files_index;
            let expanded = &self.file_tree_diff.expanded_tree_items;
            expanded.contains("group:unstaged")
                && expanded.contains("group:staged")
                && idx
                    .unstaged_folder_counts
                    .keys()
                    .all(|id| expanded.contains(id))
                && idx
                    .staged_folder_counts
                    .keys()
                    .all(|id| expanded.contains(id))
        } else {
            githunk_file_tree::all_file_items_expanded(
                changes,
                &self.file_tree_diff.expanded_tree_items,
            )
        };
        if self.file_tree_diff.changed_files_index.all_expanded != all_expanded {
            let mut updated = (*self.file_tree_diff.changed_files_index).clone();
            updated.all_expanded = all_expanded;
            self.file_tree_diff.changed_files_index = Arc::new(updated);
        }
    }

    pub(crate) fn refresh_commit_files_all_expanded(&mut self, cx: &App) {
        let Some(tab) = self.active_tab() else {
            self.file_tree_diff.commit_files_all_expanded = false;
            return;
        };
        let tab = tab.read(cx);
        let files = match tab.comparison_target() {
            Some(target) => tab.comparison_files(target).unwrap_or_default(),
            None => tab
                .selected_commit()
                .and_then(|oid| tab.commit_files(oid))
                .unwrap_or_default(),
        };
        self.file_tree_diff.commit_files_all_expanded =
            githunk_file_tree::commit_items_all_expanded(
                files,
                &self.file_tree_diff.expanded_tree_items,
            );
    }

    pub(crate) fn sync_file_tree(&mut self, cx: &mut Context<Self>) {
        let Some((id, generation, worktree, changes, selected, selected_staged)) =
            self.active_tab().map(|tab| {
                let tab = tab.read(cx);
                let staged = tab.selected_change_is_staged();
                let selected = tab.selected_path().map(|path| {
                    let is_folder = !tab.changes().iter().any(|change| change.path == path);
                    if is_folder {
                        ui::selected_item_id_for_section(path, staged, true)
                    } else {
                        ui::selected_file_id_for_section(path, staged)
                    }
                });
                (
                    tab.id,
                    tab.generation,
                    tab.active_worktree.clone(),
                    tab.changes(),
                    selected,
                    staged,
                )
            })
        else {
            self.file_tree_diff.file_tree_revision = None;
            self.file_tree_diff.file_tree_last_revealed = None;
            self.file_tree_diff.changed_files_index = Arc::default();
            self.file_tree_diff
                .unstaged_file_tree
                .update(cx, |tree, cx| {
                    tree.set_items(Vec::<gpui_kit::component::tree::TreeItem>::new(), cx);
                });
            self.file_tree_diff.staged_file_tree.update(cx, |tree, cx| {
                tree.set_items(Vec::<gpui_kit::component::tree::TreeItem>::new(), cx);
            });
            return;
        };
        let selection_key = (id, worktree.clone(), selected.clone(), selected_staged);
        let selection_changed =
            self.file_tree_diff.file_tree_last_revealed.as_ref() != Some(&selection_key);
        let revision = (
            id,
            generation,
            worktree,
            self.file_tree_diff.tree_expansion_generation,
            self.file_tree_diff.file_tree_view,
        );
        let changed = self.file_tree_diff.file_tree_revision.as_ref() != Some(&revision);
        let (unstaged_items, staged_items, new_index) = if changed {
            let index = Arc::new(ui::ChangedFilesIndex::build(
                changes,
                &self.file_tree_diff.expanded_tree_items,
                self.file_tree_diff.file_tree_view,
            ));
            let unstaged = ui::build_section_change_items(
                changes,
                &self.file_tree_diff.expanded_tree_items,
                self.file_tree_diff.file_tree_view,
                ui::ChangeSection::Unstaged,
            );
            let staged = ui::build_section_change_items(
                changes,
                &self.file_tree_diff.expanded_tree_items,
                self.file_tree_diff.file_tree_view,
                ui::ChangeSection::Staged,
            );
            (Some(unstaged), Some(staged), Some(index))
        } else {
            (None, None, None)
        };
        if let Some(index) = new_index {
            self.file_tree_diff.changed_files_index = index;
        }
        self.file_tree_diff
            .unstaged_file_tree
            .update(cx, |tree, cx| {
                if let Some(items) = unstaged_items {
                    set_tree_items_preserving_scroll(tree, items, cx);
                }
                if !selected_staged && let Some(id) = selected.as_ref() {
                    if selection_changed {
                        tree.reveal_item(id, ScrollStrategy::Nearest, cx);
                    }
                    let index = tree.index_of(id);
                    tree.set_selected_index(index, cx);
                } else {
                    tree.set_selected_index(None, cx);
                }
            });
        self.file_tree_diff.staged_file_tree.update(cx, |tree, cx| {
            if let Some(items) = staged_items {
                set_tree_items_preserving_scroll(tree, items, cx);
            }
            if selected_staged && let Some(id) = selected.as_ref() {
                if selection_changed {
                    tree.reveal_item(id, ScrollStrategy::Nearest, cx);
                }
                let index = tree.index_of(id);
                tree.set_selected_index(index, cx);
            } else {
                tree.set_selected_index(None, cx);
            }
        });
        self.file_tree_diff.file_tree_revision = Some(revision);
        self.file_tree_diff.file_tree_last_revealed = Some(selection_key);
    }

    pub(crate) fn set_file_tree_view(&mut self, view: ui::FileTreeView, cx: &mut Context<Self>) {
        if self.file_tree_diff.file_tree_view == view {
            return;
        }

        self.file_tree_diff.file_tree_view = view;
        self.sync_file_tree(cx);
        cx.notify();
    }

    pub(crate) fn save_file_tree_expanded_items(&mut self) {
        const MAX_PERSISTED_EXPANDED_ITEMS: usize = 512;
        let mut items: Vec<String> = self
            .file_tree_diff
            .expanded_tree_items
            .iter()
            .filter(|id| id.starts_with("group:") || id.starts_with("dir:"))
            .map(ToString::to_string)
            .collect();
        items.sort();
        items.truncate(MAX_PERSISTED_EXPANDED_ITEMS);
        if self
            .settings_form
            .settings
            .dock
            .file_tree_expanded_items
            .as_ref()
            != Some(&items)
        {
            self.settings_form.settings.dock.file_tree_expanded_items = Some(items);
            self.save_settings();
        }
    }

    pub(crate) fn schedule_save_file_tree_expanded_items(&mut self, cx: &mut Context<Self>) {
        self.file_tree_diff.tree_expansion_save_gen =
            self.file_tree_diff.tree_expansion_save_gen.wrapping_add(1);
        if cfg!(test) {
            self.save_file_tree_expanded_items();
            return;
        }
        let save_gen = self.file_tree_diff.tree_expansion_save_gen;
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            app.update(cx, |app, _| {
                if app.file_tree_diff.tree_expansion_save_gen == save_gen {
                    app.save_file_tree_expanded_items();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn set_all_file_items_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        if expanded {
            let ids = self
                .active_tab()
                .map(|tab| ui::change_expansion_ids(tab.read(cx).changes()))
                .unwrap_or_default();
            self.file_tree_diff.expanded_tree_items.extend(ids);
        } else {
            self.file_tree_diff.expanded_tree_items.retain(|id| {
                !id.starts_with("group:")
                    && !id.starts_with("dir:unstaged:")
                    && !id.starts_with("dir:staged:")
            });
        }
        self.file_tree_diff.tree_expansion_generation += 1;
        self.schedule_save_file_tree_expanded_items(cx);
        self.sync_file_tree(cx);
        cx.notify();
    }

    pub(crate) fn set_commit_file_tree_view(
        &mut self,
        view: ui::FileTreeView,
        cx: &mut Context<Self>,
    ) {
        if self.file_tree_diff.commit_file_tree_view == view {
            return;
        }

        self.file_tree_diff.commit_file_tree_view = view;
        self.sync_commit_file_tree(cx);
        cx.notify();
    }

    pub(crate) fn set_all_commit_file_items_expanded(
        &mut self,
        expanded: bool,
        cx: &mut Context<Self>,
    ) {
        if expanded {
            let ids = self
                .active_tab()
                .map(|tab| {
                    let tab = tab.read(cx);
                    let files = match tab.comparison_target() {
                        Some(target) => tab.comparison_files(target).unwrap_or_default(),
                        None => tab
                            .selected_commit()
                            .and_then(|oid| tab.commit_files(oid))
                            .unwrap_or_default(),
                    };
                    ui::commit_expansion_ids(files)
                })
                .unwrap_or_default();
            self.file_tree_diff.expanded_tree_items.extend(ids);
        } else {
            self.file_tree_diff.expanded_tree_items.retain(|id| {
                !id.starts_with("dir:")
                    || id.starts_with("dir:unstaged:")
                    || id.starts_with("dir:staged:")
            });
        }
        self.file_tree_diff.tree_expansion_generation += 1;
        self.schedule_save_file_tree_expanded_items(cx);
        self.sync_commit_file_tree(cx);
        cx.notify();
    }

    pub(crate) fn sync_commit_file_tree(&mut self, cx: &mut Context<Self>) {
        let Some((id, generation, oid, target, files_len, selected)) =
            self.active_tab().map(|tab| {
                let tab = tab.read(cx);
                let target = tab.comparison_target();
                let oid = target.is_none().then(|| tab.selected_commit()).flatten();
                let files = match target {
                    Some(target) => tab.comparison_files(target).unwrap_or_default(),
                    None => oid
                        .and_then(|oid| tab.commit_files(oid))
                        .unwrap_or_default(),
                };
                let files_len = files.len();
                let selected = if target.is_some() {
                    tab.comparison_selected_path()
                } else {
                    tab.selected_commit_path()
                }
                .map(|path| {
                    let is_folder = !files.iter().any(|file| file.path == path);
                    ui::selected_tree_item_id(path, is_folder)
                });
                (tab.id, tab.generation, oid, target, files_len, selected)
            })
        else {
            self.file_tree_diff.commit_file_tree_revision = None;
            self.file_tree_diff.commit_file_tree_last_revealed = None;
            self.file_tree_diff.commit_files_statuses = Arc::default();
            self.file_tree_diff.commit_files_all_expanded = false;
            self.file_tree_diff.commit_file_tree.update(cx, |tree, cx| {
                tree.set_items(Vec::<gpui_kit::component::tree::TreeItem>::new(), cx);
            });
            self.file_tree_diff
                .comparison_file_tree
                .update(cx, |tree, cx| {
                    tree.set_items(Vec::<gpui_kit::component::tree::TreeItem>::new(), cx);
                });
            return;
        };
        let selection_key = (id, oid, target, selected.clone());
        let selection_changed =
            self.file_tree_diff.commit_file_tree_last_revealed.as_ref() != Some(&selection_key);
        let revision = (
            id,
            generation,
            oid,
            target,
            files_len,
            self.file_tree_diff.tree_expansion_generation,
            self.file_tree_diff.commit_file_tree_view,
        );
        let changed = self.file_tree_diff.commit_file_tree_revision.as_ref() != Some(&revision);
        let (items, new_statuses, new_all_expanded) = if changed {
            self.active_tab().map_or_else(
                || (Some(Vec::new()), Some(Arc::default()), Some(false)),
                |tab| {
                    let tab = tab.read(cx);
                    let files = match target {
                        Some(target) => tab.comparison_files(target).unwrap_or_default(),
                        None => oid
                            .and_then(|oid| tab.commit_files(oid))
                            .unwrap_or_default(),
                    };
                    let statuses: HashMap<PathBuf, githunk_git_core::ChangeKind> = files
                        .iter()
                        .map(|file| {
                            (
                                file.path.clone(),
                                file.staged
                                    .or(file.unstaged)
                                    .unwrap_or(githunk_git_core::ChangeKind::Modified),
                            )
                        })
                        .collect();
                    let all_expanded = githunk_file_tree::commit_items_all_expanded(
                        files,
                        &self.file_tree_diff.expanded_tree_items,
                    );
                    let built = ui::build_commit_items(
                        files,
                        &self.file_tree_diff.expanded_tree_items,
                        self.file_tree_diff.commit_file_tree_view,
                    );
                    (Some(built), Some(Arc::new(statuses)), Some(all_expanded))
                },
            )
        } else {
            (None, None, None)
        };
        if let Some(statuses) = new_statuses {
            self.file_tree_diff.commit_files_statuses = statuses;
        }
        if let Some(all_expanded) = new_all_expanded {
            self.file_tree_diff.commit_files_all_expanded = all_expanded;
        }
        if target.is_some() {
            self.file_tree_diff
                .comparison_file_tree
                .update(cx, |tree, cx| {
                    if let Some(items) = items {
                        set_tree_items_preserving_scroll(tree, items, cx);
                    }
                    if let Some(id) = selected {
                        if selection_changed {
                            tree.reveal_item(&id, ScrollStrategy::Nearest, cx);
                        }
                        let index = tree.index_of(&id);
                        tree.set_selected_index(index, cx);
                    } else {
                        tree.set_selected_index(None, cx);
                    }
                });
        } else {
            self.file_tree_diff.commit_file_tree.update(cx, |tree, cx| {
                if let Some(items) = items {
                    set_tree_items_preserving_scroll(tree, items, cx);
                }
                if let Some(id) = selected {
                    if selection_changed {
                        tree.reveal_item(&id, ScrollStrategy::Nearest, cx);
                    }
                    let index = tree.index_of(&id);
                    tree.set_selected_index(index, cx);
                } else {
                    tree.set_selected_index(None, cx);
                }
            });
        }
        self.file_tree_diff.commit_file_tree_revision = Some(revision);
        self.file_tree_diff.commit_file_tree_last_revealed = Some(selection_key);
    }

    pub(crate) fn select_path(&mut self, path: PathBuf, staged: bool, cx: &mut Context<Self>) {
        self.select_path_inner(path, staged, false, cx);
    }

    pub(crate) fn select_path_preserving_diff(
        &mut self,
        path: PathBuf,
        staged: bool,
        cx: &mut Context<Self>,
    ) {
        self.select_path_inner(path, staged, true, cx);
    }

    fn select_path_inner(
        &mut self,
        path: PathBuf,
        staged: bool,
        preserve_diff: bool,
        cx: &mut Context<Self>,
    ) {
        self.reset_blame_view();
        self.reset_code_pointer_state();
        self.review.active_popover = None;
        self.review.pending_jump_popover = None;
        self.file_tree_diff.file_history_range = None;
        self.file_tree_diff.file_history_expanded_oid = None;
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                if preserve_diff {
                    tab.select_preserving_diff(path, staged);
                } else if staged {
                    tab.select_staged(path);
                } else {
                    tab.select(path);
                }
                tab.error = None;
                cx.notify();
            });
            self.sync_file_tree(cx);
            self.load_diff(tab, cx);
        }
        cx.notify();
    }

    pub(crate) fn toggle_viewed(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            let newly_viewed = tab.update(cx, |tab, cx| {
                let was_viewed = tab
                    .selected_change()
                    .is_some_and(|c| tab.is_viewed(&c.path));
                tab.toggle_viewed();
                let is_viewed = tab
                    .selected_change()
                    .is_some_and(|c| tab.is_viewed(&c.path));
                cx.notify();
                !was_viewed && is_viewed
            });
            if newly_viewed {
                self.pet_file_reviewed(cx);
                if let Some(ctx) = self.review_context(cx) {
                    let (reviewed, total) = self.review_progress(&ctx, cx);
                    if total > 0 && reviewed == total {
                        self.pet_git_event(githunk_pet::PetGitEvent::ReviewAllViewed, cx);
                    }
                }
            }
        }
    }

    pub(crate) fn diff_state(
        &mut self,
        tab: &Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) -> Entity<DiffState> {
        match tab.read(cx).active_diff_target() {
            Some(target) => self.diff_state_for_target(tab, &target, cx),
            None => self.file_tree_diff.empty_diff_state.clone(),
        }
    }

    fn subscribe_diff_state(&self, state: &Entity<DiffState>, cx: &mut Context<Self>) {
        cx.subscribe(state, |app, state, event: &DiffEvent, cx| {
            app.handle_diff_event(&state, event, cx);
        })
        .detach();
    }

    pub(crate) fn diff_state_for_target(
        &mut self,
        tab: &Entity<RepoTab>,
        target: &ActiveDiff,
        cx: &mut Context<Self>,
    ) -> Entity<DiffState> {
        let (id, worktree) = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone())
        };
        let key = (id, worktree, target.clone());
        if let Some(state) = self.file_tree_diff.diff_states.get_mut(&key) {
            return state.clone();
        }
        let mode = self.file_tree_diff.diff_mode;
        let state = cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(mode));
        self.subscribe_diff_state(&state, cx);
        self.file_tree_diff.diff_states.put(key, state.clone());
        state
    }

    pub(crate) fn comparison_diff_state(
        &mut self,
        tab: &Entity<RepoTab>,
        target: Comparison,
        path: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> Entity<DiffState> {
        let (id, worktree) = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone())
        };
        let key = (id, worktree, path.to_path_buf(), target);
        if let Some(state) = self.file_tree_diff.comparison_diff_states.get_mut(&key) {
            return state.clone();
        }
        let mode = self.file_tree_diff.diff_mode;
        let state = cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(mode));
        self.subscribe_diff_state(&state, cx);
        self.file_tree_diff
            .comparison_diff_states
            .put(key, state.clone());
        state
    }

    fn apply_diff_state_preferences(
        &self,
        state: &Entity<DiffState>,
        files: Option<Vec<DiffFile>>,
        overview_patch: &str,
        cx: &mut App,
    ) {
        let mode = self.file_tree_diff.diff_mode;
        let full_context = self.file_tree_diff.diff_full_context;
        let inline_unit = self.file_tree_diff.diff_inline_mode.to_inline_unit();
        let highlight_theme = cx.theme().highlight_theme.clone();
        state.update(cx, |state, cx| {
            if let Some(files) = files {
                state.set_files(files, cx);
            }
            let has_vue = state
                .files()
                .iter()
                .any(|file| extra_language_for_path(file.path().as_str()) == Some("vue"));
            if should_bypass_syntax_highlighting(state.files()) {
                state.set_syntax_highlighter(|_, _| Vec::new(), cx);
            } else if has_vue {
                let theme = highlight_theme.clone();
                state.set_syntax_highlighter(
                    move |language, text| {
                        highlight_source_with_injections(language, text, theme.as_ref())
                    },
                    cx,
                );
            } else {
                state.clear_syntax_highlighter(cx);
            }
            if state.mode() != mode {
                state.set_mode(mode, cx);
            }
            state.set_inline_unit(inline_unit, cx);
            if full_context {
                state.set_context_lines(None, cx);
                state.expand_unchanged(cx);
                scroll_diff_to_first_change(state, overview_patch, cx);
            } else {
                state.set_context_lines(Some(3), cx);
                state.collapse_unchanged(cx);
            }
        });
    }

    fn for_each_cached_diff_state(&self, mut f: impl FnMut(&Entity<DiffState>)) {
        for (_, state) in self.file_tree_diff.diff_states.iter() {
            f(state);
        }
        for (_, state) in self.file_tree_diff.comparison_diff_states.iter() {
            f(state);
        }
    }

    pub(crate) fn set_diff_mode(
        &mut self,
        state: &Entity<DiffState>,
        mode: DiffMode,
        cx: &mut Context<Self>,
    ) {
        if self.file_tree_diff.diff_mode == mode {
            return;
        }
        self.file_tree_diff.diff_mode = mode;
        state.update(cx, |state, cx| state.set_mode(mode, cx));
        // Files that were read before the toggle keep their own state, so the
        // cached ones are switched too; otherwise going back to an earlier file
        // would show the layout the reader just turned off.
        self.for_each_cached_diff_state(|s| {
            s.update(cx, |s, cx| s.set_mode(mode, cx));
        });
        self.settings_form.settings.diff_mode = mode;
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn set_conflict_view_mode(
        &mut self,
        mode: settings::ConflictViewMode,
        cx: &mut Context<Self>,
    ) {
        if self.file_tree_diff.conflict_view_mode == mode {
            return;
        }
        self.file_tree_diff.conflict_view_mode = mode;
        self.settings_form.settings.conflict_view_mode = mode;
        self.save_settings();
        if let Some(hunk_ix) = self
            .file_tree_diff
            .conflict_model
            .as_ref()
            .filter(|model| model.total_conflicts() > 0)
            .map(|model| model.active_hunk.unwrap_or(0))
        {
            self.scroll_conflict_to_hunk(hunk_ix);
        }
        cx.notify();
    }
}
