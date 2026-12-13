use super::*;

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
                let overview_patch = if !diff.full_patch.is_empty() {
                    diff.full_patch.as_str()
                } else {
                    diff.patch.as_str()
                };
                let state = self.diff_state_for_target(&current, &target, cx);
                self.apply_diff_state_preferences(&state, Some(files), overview_patch, cx);
                current.update(cx, |tab, cx| {
                    tab.apply_diff(target, diff);
                    cx.notify();
                });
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
                            tab.finish_comparison_files_load(&worktree, target)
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
                if matches!(target, Comparison::Worktree { .. }) && result.is_ok() {
                    retain_cached(&mut app.file_tree_diff.comparison_diff_states, |key| {
                        key.0 != id || key.1 != worktree || key.3 != target
                    });
                    retain_cached(&mut app.file_tree_diff.comparison_diffs, |key| {
                        key.0 != id || key.1 != worktree || key.3 != target
                    });
                }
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
                current.update(cx, |tab, cx| {
                    if tab.generation == generation && tab.active_worktree == worktree {
                        match result {
                            Ok(files) => tab.apply_commit_files(oid, files),
                            Err(error) => {
                                tab.finish_commit_files_load(oid);
                                tab.error = Some(error.to_string());
                            }
                        }
                        cx.notify();
                    }
                });
                app.sync_commit_file_tree(cx);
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
                    tree.set_items(items, cx);
                }
                if !selected_staged && let Some(id) = selected.as_ref() {
                    tree.reveal_item(id, ScrollStrategy::Nearest, cx);
                    let index = tree.index_of(id);
                    tree.set_selected_index(index, cx);
                } else {
                    tree.set_selected_index(None, cx);
                }
            });
        self.file_tree_diff.staged_file_tree.update(cx, |tree, cx| {
            if let Some(items) = staged_items {
                tree.set_items(items, cx);
            }
            if selected_staged && let Some(id) = selected.as_ref() {
                tree.reveal_item(id, ScrollStrategy::Nearest, cx);
                let index = tree.index_of(id);
                tree.set_selected_index(index, cx);
            } else {
                tree.set_selected_index(None, cx);
            }
        });
        self.file_tree_diff.file_tree_revision = Some(revision);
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
                        tree.set_items(items, cx);
                    }
                    if let Some(id) = selected {
                        tree.reveal_item(&id, ScrollStrategy::Nearest, cx);
                        let index = tree.index_of(&id);
                        tree.set_selected_index(index, cx);
                    } else {
                        tree.set_selected_index(None, cx);
                    }
                });
        } else {
            self.file_tree_diff.commit_file_tree.update(cx, |tree, cx| {
                if let Some(items) = items {
                    tree.set_items(items, cx);
                }
                if let Some(id) = selected {
                    tree.reveal_item(&id, ScrollStrategy::Nearest, cx);
                    let index = tree.index_of(&id);
                    tree.set_selected_index(index, cx);
                } else {
                    tree.set_selected_index(None, cx);
                }
            });
        }
        self.file_tree_diff.commit_file_tree_revision = Some(revision);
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
            if has_vue {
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

    pub(crate) fn toggle_conflict_show_base(&mut self, cx: &mut Context<Self>) {
        let next = !self.file_tree_diff.conflict_show_base;
        self.file_tree_diff.conflict_show_base = next;
        self.settings_form.settings.conflict_show_base = next;
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn ensure_conflict_result_textarea(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        if let Some(editor) = self.file_tree_diff.conflict_result_textarea.clone() {
            return editor;
        }
        let conflict_language = self.file_tree_diff.conflict_editor_language.clone();
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .searchable(true);
            ui::configure_conflict_result_scrollbar(&mut state);
            ui::configure_editor_intelligence(&mut state, conflict_language);
            state
        });
        let subscription = cx.subscribe(&editor, |app, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let editor_weak = input.downgrade();
                let lang_ref = app.file_tree_diff.conflict_editor_language.clone();
                app.file_tree_diff.conflict_diagnostics_task = Some(cx.spawn(
                    async move |_, cx| {
                        cx.background_executor()
                            .timer(ui::CONFLICT_DIAGNOSTICS_DEBOUNCE)
                            .await;
                        let _ = editor_weak.update(cx, |editor_state, cx| {
                            let lang = lang_ref.borrow().clone();
                            ui::sync_editor_diagnostics(editor_state, &lang, true);
                            cx.notify();
                        });
                    },
                ));
                let value = input.read(cx).value().to_string();
                if value != app.file_tree_diff.conflict_result_last_synced {
                    app.file_tree_diff.conflict_result_last_synced = value.clone();
                    if let Some(model) = app.file_tree_diff.conflict_model.as_mut() {
                        model.manual_override = Some(value);
                    }
                    cx.notify();
                }
            }
        });
        self.file_tree_diff.conflict_result_textarea = Some(editor.clone());
        self.file_tree_diff._conflict_result_subscription = Some(subscription);
        editor
    }

    pub(crate) fn ensure_file_preview_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        if let Some(editor) = self.file_tree_diff.file_preview_editor.clone() {
            return editor;
        }
        let preview_language = self.file_tree_diff.file_preview_editor_language.clone();
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .searchable(true)
                .context_menu(false);
            ui::configure_editor_intelligence(&mut state, preview_language);
            state
        });
        self.file_tree_diff.file_preview_editor = Some(editor.clone());
        editor
    }

    pub(crate) fn sync_file_preview_editor_state(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<EditorState>> {
        if self.file_tree_diff.diff_blame_enabled {
            return None;
        }
        let tab = self.active_tab()?;
        let (key, path, text) = {
            let tab_ref = tab.read(cx);
            if tab_ref.center_view() != CenterView::FilePreview {
                return None;
            }
            let preview = tab_ref.file_preview()?;
            match &preview.content {
                githunk_git_core::RepoFilePreviewContent::Text {
                    text, is_markdown, ..
                } if !(*is_markdown && self.file_tree_diff.diff_markdown_preview) => (
                    (
                        tab_ref.id,
                        tab_ref.active_worktree.clone(),
                        preview.path.clone(),
                        text.as_ptr() as usize,
                        text.len(),
                    ),
                    preview.path.clone(),
                    text.clone(),
                ),
                _ => return None,
            }
        };
        let editor = self.ensure_file_preview_editor(window, cx);
        if self.file_tree_diff.file_preview_editor_key.as_ref() != Some(&key) {
            let lang = ui::detect_conflict_language(&path).unwrap_or_else(|| "plain".to_owned());
            *self.file_tree_diff.file_preview_editor_language.borrow_mut() = lang.clone();
            let display_text = ensure_display_trailing_newline(text.as_str()).into_owned();
            editor.update(cx, |input, cx| {
                input.set_highlighter(lang.clone(), cx);
                input.set_value(display_text, window, cx);
                ui::sync_editor_diagnostics(input, &lang, false);
            });
            self.file_tree_diff.file_preview_editor_key = Some(key);
        }
        Some(editor)
    }

    pub(crate) fn is_showing_file_preview_editor(&self, cx: &App) -> bool {
        if self.file_tree_diff.diff_blame_enabled {
            return false;
        }
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let tab_ref = tab.read(cx);
        if tab_ref.center_view() != CenterView::FilePreview {
            return false;
        }
        tab_ref.file_preview().is_some_and(|preview| {
            matches!(
                preview.content,
                githunk_git_core::RepoFilePreviewContent::Text { is_markdown, .. }
                    if !(is_markdown && self.file_tree_diff.diff_markdown_preview)
            )
        })
    }

    pub(crate) fn file_preview_selected_line_range(
        &self,
        path: &str,
        cx: &App,
    ) -> Option<DiffLineRange> {
        let editor = self.file_tree_diff.file_preview_editor.as_ref()?;
        let state = editor.read(cx);
        let range = state.selected_range();
        if range.is_empty() {
            return None;
        }
        let text = state.value();
        let (lo, hi) = super::code_context_menu::byte_range_to_line_range(
            text.as_ref(),
            range.start,
            range.end,
        );
        Some(DiffLineRange::new(
            path.to_string(),
            DiffSide::Modified,
            lo,
            hi,
        ))
    }

    pub(crate) fn sync_conflict_editor_state(
        &mut self,
        tab_id: u64,
        worktree: &Path,
        diff: &FileDiff,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = (
            tab_id,
            worktree.to_path_buf(),
            diff.path.clone(),
            diff.fingerprint,
        );
        if self.file_tree_diff.conflict_model_key.as_ref() == Some(&key)
            && self.file_tree_diff.conflict_model.is_some()
        {
            return;
        }
        let working = diff
            .conflict_stages
            .as_ref()
            .map(|s| s.working.as_str())
            .unwrap_or("");
        let model = ui::ThreeWayConflictModel::parse(working, diff.conflict_stages.as_ref());
        let has_conflicts = model.total_conflicts() > 0;
        let initial_result = model.live_result();
        let first_conflict_offset = first_conflict_marker_offset(&initial_result);
        self.file_tree_diff.conflict_model_key = Some(key);
        self.file_tree_diff.conflict_model = Some(model);
        self.file_tree_diff.conflict_inline_editing = false;
        self.file_tree_diff.conflict_result_last_synced = initial_result.clone();
        self.file_tree_diff.conflict_current_scroll = ui::ConflictPaneScroll::new();
        self.file_tree_diff.conflict_incoming_scroll = ui::ConflictPaneScroll::new();
        if has_conflicts {
            self.scroll_conflict_to_hunk(0);
        }
        let lang = ui::detect_conflict_language(&diff.path).unwrap_or_else(|| "plain".to_owned());
        *self.file_tree_diff.conflict_editor_language.borrow_mut() = lang.clone();
        self.file_tree_diff.conflict_diagnostics_task = None;
        let editor = self.ensure_conflict_result_textarea(window, cx);
        editor.update(cx, |input, cx| {
            input.set_highlighter(lang.clone(), cx);
            input.set_value(initial_result, window, cx);
            ui::sync_editor_diagnostics(input, &lang, true);
            if let Some(offset) = first_conflict_offset {
                input.set_selected_range(offset..offset, cx);
            }
        });
    }

    fn sync_conflict_textarea_from_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self
            .file_tree_diff
            .conflict_model
            .as_ref()
            .map(ui::ThreeWayConflictModel::live_result)
        else {
            return;
        };
        if self.file_tree_diff.conflict_result_last_synced != text {
            self.file_tree_diff.conflict_result_last_synced = text.clone();
            self.file_tree_diff.conflict_diagnostics_task = None;
            let lang = self.file_tree_diff.conflict_editor_language.borrow().clone();
            let textarea = self.ensure_conflict_result_textarea(window, cx);
            textarea.update(cx, |input, cx| {
                input.replace_all(text, window, cx);
                ui::sync_editor_diagnostics(input, &lang, true);
            });
        }
    }

    pub(crate) fn conflict_toggle_hunk_side(
        &mut self,
        hunk_index: usize,
        side: ui::ConflictSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(model) = self.file_tree_diff.conflict_model.as_mut() {
            model.toggle_side(hunk_index, side);
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn conflict_set_hunk_choice(
        &mut self,
        hunk_index: usize,
        choice: ui::ConflictHunkChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(model) = self.file_tree_diff.conflict_model.as_mut() {
            model.set_choice(hunk_index, choice);
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn conflict_apply_all_choice(
        &mut self,
        choice: ui::ConflictHunkChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(model) = self.file_tree_diff.conflict_model.as_mut() {
            model.apply_all(choice);
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn conflict_sync_result_from_choices(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(model) = self.file_tree_diff.conflict_model.as_mut() {
            model.clear_manual_override();
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn conflict_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self
            .file_tree_diff
            .conflict_model
            .as_mut()
            .is_some_and(ui::ThreeWayConflictModel::undo);
        if changed {
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
        changed
    }

    pub(crate) fn conflict_redo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self
            .file_tree_diff
            .conflict_model
            .as_mut()
            .is_some_and(ui::ThreeWayConflictModel::redo);
        if changed {
            self.sync_conflict_textarea_from_model(window, cx);
            cx.notify();
        }
        changed
    }

    pub(crate) fn save_active_resolved_conflict(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let (target, change_is_conflict, is_submodule_diff, busy) = {
            let tab_ref = tab.read(cx);
            let target = tab_ref.active_diff_target();
            let change_is_conflict = matches!(target, Some(ActiveDiff::Worktree { .. }))
                && tab_ref.selected_change().is_some_and(|c| c.is_conflict());
            let is_submodule_diff = tab_ref.diff().is_some_and(|d| d.submodule.is_some());
            (
                target,
                change_is_conflict,
                is_submodule_diff,
                tab_ref.busy.is_some(),
            )
        };
        let Some(ActiveDiff::Worktree { path }) = target else {
            return false;
        };
        if !change_is_conflict || is_submodule_diff {
            return false;
        }
        if busy {
            return true;
        }
        if let Some(model) = self.file_tree_diff.conflict_model.as_ref() {
            if model.is_ready_to_save() {
                let content = model.live_result();
                self.save_and_stage_resolved_conflict(path, content, cx);
            } else {
                let diff_state = self.diff_state(&tab, cx);
                self.conflict_step_unresolved(&diff_state, true, cx);
            }
            return true;
        }
        false
    }

    pub(crate) fn toggle_conflict_inline_editing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.file_tree_diff.conflict_inline_editing = !self.file_tree_diff.conflict_inline_editing;
        if self.file_tree_diff.conflict_inline_editing {
            let editor = self.ensure_conflict_result_textarea(window, cx);
            let focus = editor.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        } else {
            let focus = self.file_tree_diff.conflict_focus_handle.clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn scroll_conflict_to_hunk(&self, hunk_ix: usize) {
        let Some(model) = self.file_tree_diff.conflict_model.as_ref() else {
            return;
        };
        let show_base = self.file_tree_diff.conflict_show_base;
        if self.file_tree_diff.conflict_view_mode == settings::ConflictViewMode::Inline {
            if let Some(row) = ui::conflict_inline_row_index_for_hunk(model, show_base, hunk_ix) {
                self.file_tree_diff
                    .conflict_current_scroll
                    .vertical
                    .scroll_to_item(row, ScrollStrategy::Center);
            }
        } else {
            if let Some(row) = ui::conflict_row_index_for_hunk(
                model,
                ui::ConflictSide::Current,
                show_base,
                hunk_ix,
            ) {
                self.file_tree_diff
                    .conflict_current_scroll
                    .vertical
                    .scroll_to_item(row, ScrollStrategy::Center);
            }
            if let Some(row) = ui::conflict_row_index_for_hunk(
                model,
                ui::ConflictSide::Incoming,
                show_base,
                hunk_ix,
            ) {
                self.file_tree_diff
                    .conflict_incoming_scroll
                    .vertical
                    .scroll_to_item(row, ScrollStrategy::Center);
            }
        }
    }

    pub(crate) fn conflict_step_unresolved(
        &mut self,
        _diff_state: &Entity<DiffState>,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        let mode = self.file_tree_diff.conflict_view_mode;
        if let Some(hunk_ix) = self
            .file_tree_diff
            .conflict_model
            .as_mut()
            .and_then(|model| model.next_unresolved(forward))
        {
            if mode == settings::ConflictViewMode::Inline {
                self.file_tree_diff.conflict_inline_editing = false;
            }
            self.scroll_conflict_to_hunk(hunk_ix);
            cx.notify();
        }
    }

    pub(crate) fn is_showing_structured_conflict(&self, cx: &App) -> bool {
        if self.file_tree_diff.conflict_model.is_none()
            || (self.file_tree_diff.conflict_view_mode == settings::ConflictViewMode::Inline
                && self.file_tree_diff.conflict_inline_editing)
        {
            return false;
        }
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let tab_ref = tab.read(cx);
        if tab_ref.center_view() != CenterView::Diff {
            return false;
        }
        let is_worktree = tab_ref.selected_commit().is_none()
            && tab_ref.comparison_target().is_none()
            && tab_ref.selected_commits().is_empty();
        is_worktree
            && tab_ref.selected_change().is_some_and(|c| c.is_conflict())
            && tab_ref.diff().is_none_or(|d| d.submodule.is_none())
    }

    pub(crate) fn active_conflict_path(&self, cx: &App) -> Option<String> {
        self.active_tab().and_then(|tab| {
            tab.read(cx)
                .selected_change()
                .map(|c| c.path.display().to_string())
        })
    }

    pub(crate) fn scroll_conflict_side_to_line(
        &self,
        side: gpui_kit::component::diff::DiffSide,
        line: usize,
    ) {
        let Some(model) = self.file_tree_diff.conflict_model.as_ref() else {
            return;
        };
        let (conflict_side, scroll) = match side {
            gpui_kit::component::diff::DiffSide::Original => (
                ui::ConflictSide::Current,
                &self.file_tree_diff.conflict_current_scroll.vertical,
            ),
            gpui_kit::component::diff::DiffSide::Modified => (
                ui::ConflictSide::Incoming,
                &self.file_tree_diff.conflict_incoming_scroll.vertical,
            ),
        };
        if let Some(row) = ui::conflict_row_index_for_line(
            model,
            conflict_side,
            self.file_tree_diff.conflict_show_base,
            line,
        ) {
            scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    pub(crate) fn conflict_click_line(
        &mut self,
        side: ui::ConflictSide,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.active_conflict_path(cx) else {
            return;
        };
        let diff_side = match side {
            ui::ConflictSide::Current => DiffSide::Original,
            ui::ConflictSide::Incoming => DiffSide::Modified,
        };
        let pos = DiffLinePosition::new(path, diff_side, line);
        self.set_code_cursor(pos.clone(), cx);
        self.file_tree_diff.conflict_focus_handle.focus(window, cx);
        self.search_inputs
            .diff_search
            .record_clicked_position(pos, DiffMode::Split);
    }

    pub(crate) fn conflict_select_word(
        &mut self,
        side: ui::ConflictSide,
        line: usize,
        byte_offset: usize,
        word: String,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.active_conflict_path(cx) else {
            return;
        };
        if let Some(model) = self.file_tree_diff.conflict_model.as_ref() {
            self.search_inputs
                .diff_search
                .sync_for_conflict_model(&path, model);
        }
        let diff_side = match side {
            ui::ConflictSide::Current => gpui_kit::component::diff::DiffSide::Original,
            ui::ConflictSide::Incoming => gpui_kit::component::diff::DiffSide::Modified,
        };
        if self.search_inputs.diff_search.select_word_in_conflict(
            &path,
            diff_side,
            line,
            byte_offset,
            &word,
        ) {
            cx.notify();
        }
    }

    pub(crate) fn set_diff_split_ratio(
        &mut self,
        ratio: f32,
        persist: bool,
        cx: &mut Context<Self>,
    ) {
        if !ratio.is_finite() {
            return;
        }
        let clamped = ratio.clamp(
            settings::DIFF_SPLIT_RATIO_MIN,
            settings::DIFF_SPLIT_RATIO_MAX,
        );
        let changed = (self.file_tree_diff.diff_split_ratio - clamped).abs() > 0.0005;
        if changed {
            self.file_tree_diff.diff_split_ratio = clamped;
        }
        if persist {
            let stored = if (clamped - settings::DEFAULT_DIFF_SPLIT_RATIO).abs() < 0.001 {
                None
            } else {
                Some(clamped)
            };
            if self.settings_form.settings.diff_split_ratio != stored {
                self.settings_form.settings.diff_split_ratio = stored;
                self.save_settings();
            }
        }
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn toggle_diff_markdown_preview(&mut self, cx: &mut Context<Self>) {
        let next = !self.file_tree_diff.diff_markdown_preview;
        self.file_tree_diff.diff_markdown_preview = next;
        self.settings_form.settings.diff_markdown_preview = next;
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn toggle_diff_full_context(
        &mut self,
        state: &Entity<DiffState>,
        cx: &mut Context<Self>,
    ) {
        let next = !self.file_tree_diff.diff_full_context;
        self.file_tree_diff.diff_full_context = next;
        let apply = |state: &Entity<DiffState>, cx: &mut Context<Self>| {
            state.update(cx, |state, cx| {
                if next {
                    state.set_context_lines(None, cx);
                    state.expand_unchanged(cx);
                } else {
                    state.set_context_lines(Some(3), cx);
                    state.collapse_unchanged(cx);
                }
            });
        };
        apply(state, cx);
        self.for_each_cached_diff_state(|s| apply(s, cx));
        self.settings_form.settings.diff_full_context = next;
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn set_diff_inline_mode(
        &mut self,
        state: &Entity<DiffState>,
        mode: settings::DiffInlineMode,
        cx: &mut Context<Self>,
    ) {
        if self.file_tree_diff.diff_inline_mode == mode {
            return;
        }
        self.file_tree_diff.diff_inline_mode = mode;
        let unit = mode.to_inline_unit();
        state.update(cx, |state, cx| state.set_inline_unit(unit, cx));
        self.for_each_cached_diff_state(|s| {
            s.update(cx, |s, cx| s.set_inline_unit(unit, cx));
        });
        self.settings_form.settings.diff_inline_mode = mode;
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn set_active_hunk_index(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.file_tree_diff.active_hunk_index != index {
            self.file_tree_diff.active_hunk_index = index;
            cx.notify();
        }
    }

    pub(crate) fn apply_partial_patch(
        &mut self,
        patch: String,
        kind: PartialPatchKind,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let busy_label = match kind {
            PartialPatchKind::Stage => t!("diff.stage_hunk_busy").to_string(),
            PartialPatchKind::Unstage => t!("diff.unstage_hunk_busy").to_string(),
            PartialPatchKind::Discard => t!("diff.discard_hunk_busy").to_string(),
        };
        let op_name = match kind {
            PartialPatchKind::Stage => "stage-patch",
            PartialPatchKind::Unstage => "unstage-patch",
            PartialPatchKind::Discard => "discard-patch",
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(busy_label);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let cli = self.cli.clone();
        let app = cx.entity();
        let patch_bytes = patch.into_bytes();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || {
                    githunk_executor::MutationGate::global().with_write(&context.common_dir, || {
                        match kind {
                            PartialPatchKind::Stage => {
                                githunk_git_core::stage_patch(&cli, &context, &patch_bytes)
                            }
                            PartialPatchKind::Unstage => {
                                githunk_git_core::unstage_patch(&cli, &context, &patch_bytes)
                            }
                            PartialPatchKind::Discard => {
                                githunk_git_core::discard_patch(&cli, &context, &patch_bytes)
                            }
                        }
                    })
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed("git", op_name, "partial patch".to_string(), started);
                            tab.finish_operation(operation_generation)
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                op_name,
                                error.to_string(),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return false;
                            }
                            tab.error = Some(error.to_string());
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn reset_blame_view(&mut self) {
        self.file_tree_diff.diff_blame_enabled = false;
        self.file_tree_diff.blame_expanded_line = None;
        self.file_tree_diff.blame_rev_override = None;
        self.file_tree_diff.blame_rev_stack.clear();
        ui::clear_blame_render_cache();
    }

    pub(crate) fn toggle_diff_blame(&mut self, cx: &mut Context<Self>) {
        self.review.active_popover = None;
        self.review.pending_jump_popover = None;
        if self.file_tree_diff.diff_blame_enabled {
            self.reset_blame_view();
        } else {
            self.file_tree_diff.diff_blame_enabled = true;
            self.ensure_active_blame_loaded(cx);
        }
        cx.notify();
    }

    pub(crate) fn toggle_blame_line(
        &mut self,
        pos: DiffLinePosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.file_tree_diff.diff_blame_enabled {
            return;
        }
        self.set_code_cursor(pos.clone(), cx);
        self.file_tree_diff.blame_focus_handle.focus(window, cx);
        if self.file_tree_diff.blame_expanded_line.as_ref() == Some(&pos) {
            self.file_tree_diff.blame_expanded_line = None;
        } else {
            self.file_tree_diff.blame_expanded_line = Some(pos);
        }
        cx.notify();
    }

    pub(crate) fn click_blame_code_line(
        &mut self,
        pos: DiffLinePosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.file_tree_diff.diff_blame_enabled {
            return;
        }
        self.set_code_cursor(pos.clone(), cx);
        self.file_tree_diff.blame_focus_handle.focus(window, cx);
        self.file_tree_diff.blame_expanded_line = Some(pos);
        cx.notify();
    }

    pub(crate) fn close_blame_line(&mut self, cx: &mut Context<Self>) {
        if self.file_tree_diff.blame_expanded_line.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn annotate_previous_blame(
        &mut self,
        prev_path: PathBuf,
        prev_rev: String,
        cx: &mut Context<Self>,
    ) {
        let current_entry = if let Some((path, rev)) = self.file_tree_diff.blame_rev_override.take()
        {
            Some((path, Some(rev)))
        } else if let Some(key) = self.active_blame_key(cx) {
            Some((key.2, key.3))
        } else {
            None
        };
        if let Some(entry) = current_entry {
            self.file_tree_diff.blame_rev_stack.push(entry);
        }
        self.file_tree_diff.diff_blame_enabled = true;
        self.file_tree_diff.blame_expanded_line = None;
        self.file_tree_diff.blame_rev_override = Some((prev_path, prev_rev));
        self.ensure_active_blame_loaded(cx);
        cx.notify();
    }

    pub(crate) fn blame_go_back(&mut self, cx: &mut Context<Self>) {
        let Some((path, rev)) = self.file_tree_diff.blame_rev_stack.pop() else {
            self.blame_reset_revision(cx);
            return;
        };
        self.file_tree_diff.blame_expanded_line = None;
        self.file_tree_diff.blame_rev_override = rev.map(|r| (path, r));
        self.ensure_active_blame_loaded(cx);
        cx.notify();
    }

    pub(crate) fn blame_reset_revision(&mut self, cx: &mut Context<Self>) {
        self.file_tree_diff.blame_expanded_line = None;
        self.file_tree_diff.blame_rev_override = None;
        self.file_tree_diff.blame_rev_stack.clear();
        self.ensure_active_blame_loaded(cx);
        cx.notify();
    }

    pub(crate) fn active_blame_key(&self, cx: &App) -> Option<BlameCacheKey> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let tab_id = tab_ref.id;
        let worktree = tab_ref.active_worktree.clone();
        if let Some((override_path, override_rev)) = self.file_tree_diff.blame_rev_override.as_ref()
        {
            return Some((
                tab_id,
                worktree,
                override_path.clone(),
                Some(override_rev.clone()),
            ));
        }
        match tab_ref.center_view() {
            CenterView::FilePreview => {
                let path = tab_ref.file_preview_path()?.to_path_buf();
                Some((tab_id, worktree, path, None))
            }
            CenterView::Diff => match tab_ref.active_diff_target()? {
                ActiveDiff::Worktree { path } => Some((tab_id, worktree, path, None)),
                ActiveDiff::Commit { oid, path } => Some((
                    tab_id,
                    worktree,
                    path,
                    Some(githunk_git_core::oid_hex(&oid)),
                )),
                ActiveDiff::Comparison { comparison, path } => match comparison {
                    Comparison::Commits(pair) => Some((
                        tab_id,
                        worktree,
                        path,
                        Some(githunk_git_core::oid_hex(&pair.target)),
                    )),
                    Comparison::Worktree { .. } => Some((tab_id, worktree, path, None)),
                },
            },
            CenterView::Graph => None,
        }
    }

    pub(crate) fn ensure_active_blame_loaded(&mut self, cx: &mut Context<Self>) {
        if !self.file_tree_diff.diff_blame_enabled {
            return;
        }
        let Some(key) = self.active_blame_key(cx) else {
            return;
        };
        if self.file_tree_diff.blame_cache.contains(&key) {
            return;
        }
        let Some(context) = self
            .active_tab()
            .and_then(|tab| tab.read(cx).snapshot.as_ref().map(|s| s.context.clone()))
        else {
            return;
        };
        self.file_tree_diff
            .blame_cache
            .put(key.clone(), BlameCacheEntry::Loading);
        let cli = self.cli.clone();
        let path = key.2.clone();
        let rev = key.3.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                move || githunk_git_core::load_file_blame(&context, &cli, rev.as_deref(), &path),
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let entry = match result {
                    Ok(blame) => BlameCacheEntry::Loaded(Arc::new(blame)),
                    Err(err) => BlameCacheEntry::Failed(err.to_string()),
                };
                app.file_tree_diff.blame_cache.put(key, entry);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_blame_commit(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        let Some(tab_id) = self.active_tab().map(|tab| tab.read(cx).id) else {
            return;
        };
        self.show_graph(cx);
        self.reveal_sidebar_commit(tab_id, oid, cx);
    }

    pub(crate) fn blame_view_layer(&mut self, cx: &mut Context<Self>) -> ui::BlameViewLayer {
        let enabled = self.file_tree_diff.diff_blame_enabled;
        if enabled {
            self.ensure_active_blame_loaded(cx);
        }
        let mut loading = false;
        let mut error = None;
        let mut file_blame = None;
        if enabled && let Some(key) = self.active_blame_key(cx) {
            match self.file_tree_diff.blame_cache.peek(&key) {
                Some(BlameCacheEntry::Loading) => loading = true,
                Some(BlameCacheEntry::Loaded(blame)) => file_blame = Some(Arc::clone(blame)),
                Some(BlameCacheEntry::Failed(err)) => error = Some(err.clone()),
                None => {}
            }
        }
        let current_path = self.active_code_file_path(cx);
        let cursor_line = self
            .active_code_cursor(cx)
            .filter(|pos| {
                current_path
                    .as_deref()
                    .is_some_and(|path| pos.path().as_str() == path)
            })
            .map(|pos| pos.line());
        let focus_handle = self.file_tree_diff.blame_focus_handle.clone();
        let app_weak = cx.weak_entity();
        ui::BlameViewLayer {
            enabled,
            loading,
            error,
            file_blame,
            expanded_line: self.file_tree_diff.blame_expanded_line.clone(),
            cursor_line,
            focus_handle: Some(focus_handle),
            rev_override: self.file_tree_diff.blame_rev_override.clone(),
            can_go_back: !self.file_tree_diff.blame_rev_stack.is_empty(),
            scroll_handle: self.file_tree_diff.blame_scroll.clone(),
            on_toggle: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, _, cx| {
                    app.update(cx, |app, cx| app.toggle_diff_blame(cx)).ok();
                }
            }),
            on_toggle_line: std::rc::Rc::new({
                let app = app_weak.clone();
                move |pos, window, cx| {
                    app.update(cx, |app, cx| app.toggle_blame_line(pos, window, cx))
                        .ok();
                }
            }),
            on_click_code_line: Some(std::rc::Rc::new({
                let app = app_weak.clone();
                move |pos, window, cx| {
                    app.update(cx, |app, cx| app.click_blame_code_line(pos, window, cx))
                        .ok();
                }
            })),
            on_close_detail: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| app.close_blame_line(cx)).ok();
                }
            }),
            on_open_commit: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, _, cx| {
                    app.update(cx, |app, cx| app.open_blame_commit(oid, cx))
                        .ok();
                }
            }),
            on_annotate_previous: std::rc::Rc::new({
                let app = app_weak.clone();
                move |prev_path, prev_rev, _, cx| {
                    app.update(cx, |app, cx| {
                        app.annotate_previous_blame(prev_path, prev_rev, cx)
                    })
                    .ok();
                }
            }),
            on_blame_back: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| app.blame_go_back(cx)).ok();
                }
            }),
            on_blame_reset: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| app.blame_reset_revision(cx)).ok();
                }
            }),
            on_row_context_menu: Some(std::rc::Rc::new(move |line_no, menu, window, cx| {
                let Some(app) = app_weak.upgrade() else {
                    return menu;
                };
                app.update(cx, |app, cx| {
                    app.build_blame_context_menu(line_no, menu, window, cx)
                })
            })),
        }
    }

    pub(crate) fn toggle_file_history(&mut self, cx: &mut Context<Self>) {
        self.file_tree_diff.file_history_open = !self.file_tree_diff.file_history_open;
        if self.file_tree_diff.file_history_open {
            self.file_tree_diff.file_history_range = None;
            self.file_tree_diff.file_history_expanded_oid = None;
            self.ensure_active_file_history_loaded(cx);
        }
        cx.notify();
    }

    pub(crate) fn open_selection_history(
        &mut self,
        start_line: usize,
        end_line: usize,
        cx: &mut Context<Self>,
    ) {
        let lo = start_line.min(end_line).max(1);
        let hi = start_line.max(end_line).max(1);
        self.file_tree_diff.file_history_open = true;
        self.file_tree_diff.file_history_range = Some((lo, hi));
        self.file_tree_diff.file_history_expanded_oid = None;
        self.ensure_active_file_history_loaded(cx);
        cx.notify();
    }

    pub(crate) fn clear_file_history_range(&mut self, cx: &mut Context<Self>) {
        if self.file_tree_diff.file_history_range.take().is_some() {
            self.file_tree_diff.file_history_expanded_oid = None;
            self.ensure_active_file_history_loaded(cx);
            cx.notify();
        }
    }

    pub(crate) fn close_file_history(&mut self, cx: &mut Context<Self>) {
        if self.file_tree_diff.file_history_open {
            self.file_tree_diff.file_history_open = false;
            self.file_tree_diff.file_history_range = None;
            self.file_tree_diff.file_history_expanded_oid = None;
            cx.notify();
        }
    }

    pub(crate) fn toggle_file_history_patch(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        if self.file_tree_diff.file_history_expanded_oid == Some(oid) {
            self.file_tree_diff.file_history_expanded_oid = None;
        } else {
            self.file_tree_diff.file_history_expanded_oid = Some(oid);
        }
        cx.notify();
    }

    pub(crate) fn active_file_history_key(&self, cx: &App) -> Option<FileHistoryCacheKey> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let tab_id = tab_ref.id;
        let worktree = tab_ref.active_worktree.clone();
        let path = match tab_ref.center_view() {
            CenterView::FilePreview => tab_ref.file_preview_path()?.to_path_buf(),
            CenterView::Diff => tab_ref.active_diff_target()?.path().to_path_buf(),
            CenterView::Graph => return None,
        };
        Some((
            tab_id,
            worktree,
            path,
            self.file_tree_diff.file_history_range,
        ))
    }

    pub(crate) fn ensure_active_file_history_loaded(&mut self, cx: &mut Context<Self>) {
        if !self.file_tree_diff.file_history_open {
            return;
        }
        let Some(key) = self.active_file_history_key(cx) else {
            return;
        };
        if self.file_tree_diff.file_history_cache.contains(&key) {
            return;
        }
        let Some(context) = self
            .active_tab()
            .and_then(|tab| tab.read(cx).snapshot.as_ref().map(|s| s.context.clone()))
        else {
            return;
        };
        self.file_tree_diff
            .file_history_cache
            .put(key.clone(), FileHistoryCacheEntry::Loading);
        let cli = self.cli.clone();
        let path = key.2.clone();
        let range = key.3;
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                move || match range {
                    Some((lo, hi)) => {
                        githunk_git_core::load_line_history(&context, &cli, &path, lo, hi, 100)
                    }
                    None => githunk_git_core::load_file_history(&context, &cli, &path, 200),
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let entry = match result {
                    Ok(entries) => FileHistoryCacheEntry::Loaded(Arc::new(entries)),
                    Err(err) => FileHistoryCacheEntry::Failed(err.to_string()),
                };
                app.file_tree_diff.file_history_cache.put(key, entry);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn file_history_view_layer(
        &mut self,
        cx: &mut Context<Self>,
    ) -> ui::FileHistoryViewLayer {
        let open = self.file_tree_diff.file_history_open;
        if open {
            self.ensure_active_file_history_loaded(cx);
        }
        let mut loading = false;
        let mut error = None;
        let mut entries = None;
        let mut current_path = None;
        if let Some(key) = self.active_file_history_key(cx) {
            current_path = Some(key.2.clone());
            if open {
                match self.file_tree_diff.file_history_cache.peek(&key) {
                    Some(FileHistoryCacheEntry::Loading) => loading = true,
                    Some(FileHistoryCacheEntry::Loaded(list)) => entries = Some(Arc::clone(list)),
                    Some(FileHistoryCacheEntry::Failed(err)) => error = Some(err.clone()),
                    None => {}
                }
            }
        }
        let selected_oid = self.active_tab().and_then(|tab| {
            let tab_ref = tab.read(cx);
            match tab_ref.active_diff_target() {
                Some(ActiveDiff::Commit { oid, .. }) => Some(oid),
                Some(ActiveDiff::Comparison {
                    comparison: Comparison::Worktree { oid },
                    ..
                }) => Some(oid),
                _ => None,
            }
        });
        let app_weak = cx.weak_entity();
        ui::FileHistoryViewLayer {
            open,
            loading,
            error,
            current_path,
            line_range: self.file_tree_diff.file_history_range,
            entries,
            selected_oid,
            expanded_oid: self.file_tree_diff.file_history_expanded_oid,
            on_toggle: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, _, cx| {
                    app.update(cx, |app, cx| app.toggle_file_history(cx)).ok();
                }
            }),
            on_open_selection: std::rc::Rc::new({
                let app = app_weak.clone();
                move |lo, hi, _, cx| {
                    app.update(cx, |app, cx| app.open_selection_history(lo, hi, cx))
                        .ok();
                }
            }),
            on_clear_range: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| app.clear_file_history_range(cx))
                        .ok();
                }
            }),
            on_close: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| app.close_file_history(cx)).ok();
                }
            }),
            on_open_commit: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, _, cx| {
                    app.update(cx, |app, cx| app.open_blame_commit(oid, cx))
                        .ok();
                }
            }),
            on_toggle_patch: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, _, cx| {
                    app.update(cx, |app, cx| app.toggle_file_history_patch(oid, cx))
                        .ok();
                }
            }),
            on_select_revision: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, path, _, cx| {
                    app.update(cx, |app, cx| app.open_file_history_revision(oid, path, cx))
                        .ok();
                }
            }),
            on_compare_with_worktree: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, path, _, cx| {
                    app.update(cx, |app, cx| {
                        app.compare_file_history_with_worktree(oid, path, cx)
                    })
                    .ok();
                }
            }),
            on_restore_version: std::rc::Rc::new(move |oid, path, _, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        app.restore_file_history_version(oid, path, cx)
                    })
                    .ok();
            }),
        }
    }

    /// IDEA/Fork-style File History click: selects `oid` + `path` in the left
    /// Diff pane while keeping the File History drawer open.
    pub(crate) fn open_file_history_revision(
        &mut self,
        oid: [u8; 20],
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.reset_blame_view();
        tab.update(cx, |tab, cx| {
            tab.select_commit_single(oid);
            tab.select_commit_path(path.clone());
            tab.error = None;
            cx.notify();
        });
        let has_files = tab.read(cx).commit_files(oid).is_some();
        if has_files {
            self.load_commit_diff(tab, cx);
        } else {
            self.load_commit_files(tab, oid, cx);
        }
        self.sync_commit_file_tree(cx);
        cx.notify();
    }

    /// Compares a historical revision of `path` directly against the current
    /// working tree in the left Diff pane.
    pub(crate) fn compare_file_history_with_worktree(
        &mut self,
        oid: [u8; 20],
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.reset_blame_view();
        tab.update(cx, |tab, cx| {
            tab.select_commit_single(oid);
            tab.compare_commit_with_worktree(oid);
            tab.select_comparison_path(path.clone());
            tab.error = None;
            cx.notify();
        });
        let target = Comparison::Worktree { oid };
        self.sync_commit_file_tree(cx);
        self.load_comparison_files(tab.clone(), target, cx);
        self.load_comparison_diff(tab, cx);
        cx.notify();
    }

    /// Restores `path` in the working tree to its contents at `oid` via
    /// `git checkout <oid> -- <path>`.
    pub(crate) fn restore_file_history_version(
        &mut self,
        oid: [u8; 20],
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            let context = tab.snapshot.as_ref()?.context.clone();
            Some((tab.id, context, tab.active_worktree.clone()))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("history.restoring").to_string());
            tab.error = None;
            tab.notice = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let oid_hex = githunk_git_core::oid_hex(&oid);
        let short_oid: String = oid_hex.chars().take(7).collect();
        let path_str = path.to_string_lossy().into_owned();
        let notice = t!(
            "history.restored_notice",
            path = &path_str,
            rev = &short_oid
        )
        .to_string();
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || {
                    githunk_executor::MutationGate::global().with_write(&context.common_dir, || {
                        cli.run(&context.work_dir, &["checkout", &oid_hex, "--", &path_str])
                    })
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut succeeded = false;
                let accepted = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                        || !tab.finish_operation(operation_generation)
                    {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            tab.notice = Some(notice);
                            succeeded = true;
                        }
                        Err(err) => {
                            tab.error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                    true
                });
                if accepted {
                    app.suppress_watcher_after_internal_op();
                    if succeeded {
                        app.refresh_tab(current, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn peek_active_diff_state(&self, cx: &App) -> Option<Entity<DiffState>> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let id = tab_ref.id;
        let worktree = tab_ref.active_worktree.clone();
        match tab_ref.center_view() {
            CenterView::Diff => {
                let target = tab_ref.active_diff_target()?;
                match target {
                    ActiveDiff::Comparison { comparison, path } => self
                        .file_tree_diff
                        .comparison_diff_states
                        .peek(&(id, worktree, path, comparison))
                        .cloned(),
                    _ => self
                        .file_tree_diff
                        .diff_states
                        .peek(&(id, worktree, target))
                        .cloned(),
                }
            }
            CenterView::FilePreview | CenterView::Graph => None,
        }
    }

    pub(crate) fn active_diff_state(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<Entity<DiffState>> {
        let tab = self.active_tab()?;
        match tab.read(cx).center_view() {
            CenterView::Diff => {
                let target = tab.read(cx).active_diff_target()?;
                match target {
                    ActiveDiff::Comparison { comparison, path } => {
                        Some(self.comparison_diff_state(&tab, comparison, &path, cx))
                    }
                    _ => Some(self.diff_state(&tab, cx)),
                }
            }
            CenterView::FilePreview | CenterView::Graph => None,
        }
    }

    pub(crate) fn is_showing_text_diff(&self, cx: &App) -> bool {
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let tab = tab.read(cx);
        match tab.center_view() {
            CenterView::Diff => {
                let diff = match tab.active_diff_target() {
                    Some(ActiveDiff::Comparison { .. }) => tab.comparison_diff(),
                    _ => tab.diff(),
                };
                let Some(diff) = diff else {
                    return false;
                };
                let has_markdown =
                    diff.markdown_preview.is_some() || diff.markdown_before.is_some();
                let has_image = diff.image.is_some();
                diff.submodule.is_none()
                    && !(has_markdown && self.file_tree_diff.diff_markdown_preview)
                    && !has_image
            }
            CenterView::FilePreview => {
                tab.file_preview()
                    .is_some_and(|preview| match &preview.content {
                        githunk_git_core::RepoFilePreviewContent::Text { is_markdown, .. } => {
                            !(*is_markdown && self.file_tree_diff.diff_markdown_preview)
                        }
                        _ => false,
                    })
            }
            CenterView::Graph => false,
        }
    }

    pub(crate) fn active_diff_patch(&self, cx: &App) -> Option<Arc<String>> {
        let tab = self.active_tab()?;
        let tab = tab.read(cx);
        if tab.center_view() != CenterView::Diff {
            return None;
        }
        let diff = match tab.active_diff_target() {
            Some(ActiveDiff::Comparison { .. }) => tab.comparison_diff(),
            _ => tab.diff(),
        }?;
        if !diff.full_patch.is_empty() {
            Some(Arc::clone(&diff.full_patch))
        } else {
            Some(Arc::clone(&diff.patch))
        }
    }

    pub(crate) fn record_diff_text_hover(
        &mut self,
        pos: &gpui_kit::component::diff::DiffTextPosition,
    ) {
        self.file_tree_diff.hovered_code_line = Some(pos.position().clone());
        if self.file_tree_diff.code_text_dragging {
            self.file_tree_diff.code_text_drag_focus = Some(pos.position().clone());
        }
        self.search_inputs
            .diff_search
            .record_pointer_position(pos.position().clone(), pos.offset());
    }

    pub(crate) fn reset_code_pointer_state(&mut self) {
        self.file_tree_diff.hovered_code_line = None;
        self.file_tree_diff.code_text_dragging = false;
        self.file_tree_diff.code_text_drag_anchor = None;
        self.file_tree_diff.code_text_drag_focus = None;
        self.file_tree_diff.diff_line_drag_active = false;
    }

    pub(crate) fn record_diff_line_hover(&mut self, pos: Option<&DiffLinePosition>) {
        let Some(pos) = pos else {
            return;
        };
        self.file_tree_diff.hovered_code_line = Some(pos.clone());
        if self.file_tree_diff.code_text_dragging {
            self.file_tree_diff.code_text_drag_focus = Some(pos.clone());
        }
    }

    pub(crate) fn clear_hovered_code_line(&mut self) {
        self.file_tree_diff.hovered_code_line = None;
    }

    pub(crate) fn begin_code_text_drag(&mut self, shift: bool) {
        if self.file_tree_diff.diff_line_drag_active {
            return;
        }
        self.file_tree_diff.code_text_dragging = true;
        let current = self.file_tree_diff.hovered_code_line.clone().or_else(|| {
            self.search_inputs
                .diff_search
                .last_pointer_pos
                .as_ref()
                .map(|(pos, _)| pos.clone())
        });
        if !shift || self.file_tree_diff.code_text_drag_anchor.is_none() {
            self.file_tree_diff.code_text_drag_anchor = current.clone();
        }
        self.file_tree_diff.code_text_drag_focus = current;
    }

    pub(crate) fn end_code_text_drag(
        &mut self,
        released_inside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::take(&mut self.file_tree_diff.code_text_dragging) {
            if let Some(range) = self.active_code_selection_range(cx) {
                let pos =
                    DiffLinePosition::new(range.path().clone(), range.end_side(), range.end());
                self.set_code_cursor(pos, cx);
                if let Some(state) = self.active_diff_state(cx) {
                    state.read(cx).focus_handle(cx).focus(window, cx);
                }
            } else if released_inside
                && !self.file_tree_diff.diff_blame_enabled
                && !self.is_showing_structured_conflict(cx)
                && let Some(pos) = self.file_tree_diff.hovered_code_line.clone()
                && Some(pos.path().as_str()) == self.active_code_file_path(cx).as_deref()
            {
                self.record_diff_line_click(&pos, window, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn active_code_selection_range(&self, cx: &App) -> Option<DiffLineRange> {
        let active_path = self.active_code_file_path(cx)?;
        if self.file_tree_diff.diff_blame_enabled {
            return None;
        }
        let diff_state = self.peek_active_diff_state(cx)?;
        let state = diff_state.read(cx);
        let selected_lines = state.selected_lines();
        let selected_text = state.selected_text(cx);
        let files = state.files();
        let drag_endpoints = self
            .file_tree_diff
            .code_text_drag_anchor
            .as_ref()
            .zip(self.file_tree_diff.code_text_drag_focus.as_ref())
            .filter(|(a, b)| a.path().as_str() == active_path && b.path().as_str() == active_path);
        type DiffSideLinesSlice<'a> = (
            &'a [(DiffLinePosition, String)],
            &'a [(DiffLinePosition, String)],
        );
        let (orig_owned, mod_owned);
        let (original_lines, modified_lines): DiffSideLinesSlice<'_> =
            if side_lines_match_path(&self.search_inputs.diff_search.side_lines, &active_path) {
                (
                    &self.search_inputs.diff_search.side_lines.original,
                    &self.search_inputs.diff_search.side_lines.modified,
                )
            } else {
                let collected = collect_side_lines_for_path(
                    &active_path,
                    self.active_diff_patch(cx).as_deref().map(String::as_str),
                    files,
                );
                orig_owned = collected.original;
                mod_owned = collected.modified;
                (&orig_owned, &mod_owned)
            };
        let preferred_side = self
            .search_inputs
            .diff_search
            .last_pointer_pos
            .as_ref()
            .filter(|(pos, _)| pos.path().as_str() == active_path)
            .map(|(pos, _)| pos.side())
            .unwrap_or(self.search_inputs.diff_search.active_side);
        let cursor_hint = self
            .active_code_cursor(cx)
            .filter(|c| c.path().as_str() == active_path);
        resolve_code_selection_range(
            &active_path,
            selected_lines,
            &selected_text,
            drag_endpoints,
            original_lines,
            modified_lines,
            preferred_side,
            cursor_hint.as_ref(),
            files,
        )
    }

    pub(crate) fn active_code_file_path(&self, cx: &App) -> Option<String> {
        let tab = self.active_tab()?.read(cx);
        match tab.center_view() {
            CenterView::FilePreview => tab.file_preview_path().map(|p| p.display().to_string()),
            CenterView::Diff => tab
                .active_diff_target()
                .map(|target| target.path().display().to_string()),
            CenterView::Graph => None,
        }
    }

    pub(crate) fn active_code_cursor(&self, cx: &App) -> Option<DiffLinePosition> {
        let tab = self.active_tab()?.read(cx);
        let path = self.active_code_file_path(cx)?;
        if self.is_showing_file_preview_editor(cx)
            && let Some(editor) = self.file_tree_diff.file_preview_editor.as_ref()
        {
            let line = editor.read(cx).cursor_position().line as usize + 1;
            return Some(DiffLinePosition::new(path, DiffSide::Modified, line));
        }
        self.file_tree_diff
            .code_cursors
            .peek(&(tab.id, tab.active_worktree.clone(), path))
            .cloned()
    }

    pub(crate) fn set_code_cursor(&mut self, pos: DiffLinePosition, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (id, worktree) = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone())
        };
        let key = (id, worktree, pos.path().to_string());
        if self.file_tree_diff.code_cursors.peek(&key) == Some(&pos) {
            return;
        }
        self.file_tree_diff.code_cursors.put(key, pos);
        cx.notify();
    }

    pub(crate) fn handle_diff_event(
        &mut self,
        state: &Entity<DiffState>,
        event: &DiffEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            DiffEvent::SelectionStarted(_) => {
                self.file_tree_diff.diff_line_drag_active = true;
                self.file_tree_diff.code_text_dragging = false;
                self.file_tree_diff.code_text_drag_anchor = None;
                self.file_tree_diff.code_text_drag_focus = None;
            }
            DiffEvent::SelectionChanged(Some(range)) => {
                let pos =
                    DiffLinePosition::new(range.path().clone(), range.end_side(), range.end());
                self.set_code_cursor(pos, cx);
            }
            DiffEvent::SelectionEnded(range) => {
                let pos =
                    DiffLinePosition::new(range.path().clone(), range.end_side(), range.end());
                self.set_code_cursor(pos, cx);
                self.file_tree_diff.diff_line_drag_active = false;
            }
            DiffEvent::Scrolled
                if self
                    .peek_active_diff_state(cx)
                    .is_some_and(|active| active == *state) =>
            {
                let side = self.search_inputs.diff_search.active_side;
                let diff = state.read(cx);
                let top = diff.top_visible_line(side).or_else(|| {
                    let fallback = match side {
                        DiffSide::Original => DiffSide::Modified,
                        DiffSide::Modified => DiffSide::Original,
                    };
                    diff.top_visible_line(fallback)
                });
                if let Some(pos) = top {
                    self.search_inputs
                        .diff_search
                        .record_viewport_top_line(pos.line());
                }
            }
            _ => {}
        }
    }

    pub(crate) fn step_code_cursor(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.review.active_popover.is_some() {
            return false;
        }
        if self.file_tree_diff.diff_blame_enabled
            && self.file_tree_diff.blame_focus_handle.is_focused(window)
        {
            let Some(key) = self.active_blame_key(cx) else {
                return false;
            };
            let Some(BlameCacheEntry::Loaded(file_blame)) =
                self.file_tree_diff.blame_cache.peek(&key).cloned()
            else {
                return false;
            };
            let line_count = file_blame.lines.len();
            if line_count == 0 {
                return false;
            }
            let Some(path) = self.active_code_file_path(cx) else {
                return false;
            };
            let current_line = self
                .active_code_cursor(cx)
                .filter(|pos| pos.path().as_str() == path)
                .or_else(|| self.file_tree_diff.blame_expanded_line.clone())
                .map(|pos| pos.line());
            let next_line = match current_line {
                Some(line) => {
                    let ix = line.saturating_sub(1).min(line_count - 1);
                    ix.saturating_add_signed(delta).min(line_count - 1) + 1
                }
                None if delta >= 0 => 1,
                None => line_count,
            };
            let next_pos = DiffLinePosition::new(path, DiffSide::Modified, next_line);
            self.set_code_cursor(next_pos.clone(), cx);
            self.file_tree_diff.blame_expanded_line = Some(next_pos);
            self.file_tree_diff
                .blame_scroll
                .scroll_to_item(next_line - 1, ScrollStrategy::Nearest);
            cx.notify();
            return true;
        }

        if self.is_showing_structured_conflict(cx)
            && self.file_tree_diff.conflict_focus_handle.is_focused(window)
        {
            if let Some(editor) = self.file_tree_diff.conflict_result_textarea.as_ref()
                && editor.read(cx).focus_handle(cx).is_focused(window)
            {
                return false;
            }
            let Some(path) = self.active_conflict_path(cx) else {
                return false;
            };
            let Some(model) = self.file_tree_diff.conflict_model.as_ref() else {
                return false;
            };
            let current = self
                .active_code_cursor(cx)
                .filter(|pos| pos.path().as_str() == path);
            let side = match current.as_ref().map(DiffLinePosition::side) {
                Some(DiffSide::Original) | None => ui::ConflictSide::Current,
                Some(DiffSide::Modified) => ui::ConflictSide::Incoming,
            };
            let lines =
                ui::conflict_side_line_numbers(model, side, self.file_tree_diff.conflict_show_base);
            let Some(next_line) = step_sorted_line_numbers(
                &lines,
                current.as_ref().map(DiffLinePosition::line),
                delta,
            ) else {
                return false;
            };
            let target_row = ui::conflict_row_index_for_line(
                model,
                side,
                self.file_tree_diff.conflict_show_base,
                next_line,
            );
            let diff_side = match side {
                ui::ConflictSide::Current => DiffSide::Original,
                ui::ConflictSide::Incoming => DiffSide::Modified,
            };
            let next_pos = DiffLinePosition::new(path, diff_side, next_line);
            self.set_code_cursor(next_pos, cx);
            if let Some(row) = target_row {
                let scroll = match side {
                    ui::ConflictSide::Current => {
                        &self.file_tree_diff.conflict_current_scroll.vertical
                    }
                    ui::ConflictSide::Incoming => {
                        &self.file_tree_diff.conflict_incoming_scroll.vertical
                    }
                };
                scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            }
            cx.notify();
            return true;
        }

        let Some(diff_state) = self.active_diff_state(cx) else {
            return false;
        };
        if !diff_state.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        let current = self.active_code_cursor(cx);
        let patch = self.active_diff_patch(cx);
        let next_pos = {
            let state = diff_state.read(cx);
            next_diff_cursor_position(
                state,
                current.as_ref(),
                patch.as_deref().map(String::as_str),
                delta,
            )
        };
        let Some(next_pos) = next_pos else {
            return false;
        };
        self.set_code_cursor(next_pos.clone(), cx);
        diff_state.update(cx, |state, cx| {
            state.set_selected_lines(None, cx);
            state.scroll_to_line(next_pos, cx);
        });
        cx.notify();
        true
    }

    pub(crate) fn record_diff_line_click(
        &mut self,
        pos: &DiffLinePosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_code_cursor(pos.clone(), cx);
        let mode = self
            .active_diff_state(cx)
            .map(|s| {
                if !self.file_tree_diff.diff_blame_enabled {
                    s.update(cx, |state, cx| state.set_selected_lines(None, cx));
                    s.read(cx).focus_handle(cx).focus(window, cx);
                }
                s.read(cx).mode()
            })
            .unwrap_or(self.file_tree_diff.diff_mode);
        self.search_inputs
            .diff_search
            .record_clicked_position(pos.clone(), mode);
        if self.file_tree_diff.diff_blame_enabled {
            self.toggle_blame_line(pos.clone(), window, cx);
        }
    }

    pub(crate) fn focused_diff_search_side(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<gpui_kit::component::diff::DiffSide> {
        if self
            .search_inputs
            .diff_search_left_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            Some(gpui_kit::component::diff::DiffSide::Original)
        } else if self
            .search_inputs
            .diff_search_right_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            Some(gpui_kit::component::diff::DiffSide::Modified)
        } else {
            None
        }
    }

    pub(crate) fn open_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_showing_text_diff(cx) {
            return;
        }
        if self.is_showing_file_preview_editor(cx) {
            if let Some(editor) = self.sync_file_preview_editor_state(window, cx) {
                editor.read(cx).focus_handle(cx).focus(window, cx);
                window.dispatch_action(Box::new(gpui_kit::component::input::Search), cx);
            }
            return;
        }
        if self.is_showing_structured_conflict(cx) {
            if let Some(editor) = self.file_tree_diff.conflict_result_textarea.as_ref()
                && editor.read(cx).focus_handle(cx).is_focused(window)
            {
                window.dispatch_action(Box::new(gpui_kit::component::input::Search), cx);
                return;
            }
            if let (Some(path), Some(model)) = (
                self.active_conflict_path(cx),
                self.file_tree_diff.conflict_model.as_ref(),
            ) {
                self.search_inputs
                    .diff_search
                    .sync_for_conflict_model(&path, model);
                let preferred_side = self
                    .focused_diff_search_side(window, cx)
                    .or_else(|| {
                        self.search_inputs
                            .diff_search
                            .last_pointer_pos
                            .as_ref()
                            .map(|(p, _)| p.side())
                    })
                    .unwrap_or(self.search_inputs.diff_search.active_side);
                let target_side = self
                    .search_inputs
                    .diff_search
                    .resolve_target_side(preferred_side, DiffMode::Split);
                self.search_inputs.diff_search.active_side = target_side;
                self.search_inputs
                    .diff_search
                    .side_state_mut(target_side)
                    .open = true;
                let seed = self.search_inputs.diff_search.selection_term.clone();
                if !seed.is_empty() {
                    self.search_inputs
                        .diff_search
                        .side_state_mut(target_side)
                        .query = seed.clone();
                    let input = match target_side {
                        gpui_kit::component::diff::DiffSide::Original => {
                            &self.search_inputs.diff_search_left_input
                        }
                        gpui_kit::component::diff::DiffSide::Modified => {
                            &self.search_inputs.diff_search_right_input
                        }
                    };
                    input.update(cx, |input, cx| input.set_value(seed, window, cx));
                }
                self.search_inputs.diff_search.recompute_search_side(
                    target_side,
                    DiffMode::Split,
                    &[],
                );
                if let Some(pos) = self
                    .search_inputs
                    .diff_search
                    .side_state(target_side)
                    .active_match_position()
                {
                    self.search_inputs.diff_search.viewport_anchor_line = Some(pos.line());
                    self.scroll_conflict_side_to_line(pos.side(), pos.line());
                }
                let target_input = match target_side {
                    gpui_kit::component::diff::DiffSide::Original => {
                        self.search_inputs.diff_search_left_input.clone()
                    }
                    gpui_kit::component::diff::DiffSide::Modified => {
                        self.search_inputs.diff_search_right_input.clone()
                    }
                };
                Self::focus_and_select_all_input(target_input, window, cx);
                cx.notify();
                return;
            }
        }
        let patch = self.active_diff_patch(cx);
        let blame_enabled = self.file_tree_diff.diff_blame_enabled;
        let target_side = if let Some(state) = self.active_diff_state(cx) {
            let mode = if blame_enabled {
                DiffMode::Unified
            } else {
                state.read(cx).mode()
            };
            let fp = ui::files_fingerprint_fast(
                state.read(cx).files(),
                patch.as_deref().map(String::as_str),
            );
            let files = state.read(cx).files().to_vec();
            self.search_inputs.diff_search.sync_for_files(
                fp,
                mode,
                patch.as_deref().map(String::as_str),
                &files,
            );

            let preferred_side = self
                .focused_diff_search_side(window, cx)
                .or_else(|| state.read(cx).selected_lines().map(|r| r.side()))
                .or_else(|| {
                    self.search_inputs
                        .diff_search
                        .last_pointer_pos
                        .as_ref()
                        .map(|(p, _)| p.side())
                })
                .unwrap_or(self.search_inputs.diff_search.active_side);
            let target_side = self
                .search_inputs
                .diff_search
                .resolve_target_side(preferred_side, mode);
            self.search_inputs.diff_search.active_side = target_side;
            self.search_inputs
                .diff_search
                .side_state_mut(target_side)
                .open = true;

            let selected = state.read(cx).selected_text(cx);
            if let Some(term) = ui::normalize_selection_term(&selected) {
                let term = term.to_owned();
                self.search_inputs
                    .diff_search
                    .side_state_mut(target_side)
                    .query = term.clone();
                let input = match target_side {
                    gpui_kit::component::diff::DiffSide::Original => {
                        &self.search_inputs.diff_search_left_input
                    }
                    gpui_kit::component::diff::DiffSide::Modified => {
                        &self.search_inputs.diff_search_right_input
                    }
                };
                input.update(cx, |input, cx| {
                    input.set_value(term, window, cx);
                });
            }

            self.search_inputs
                .diff_search
                .recompute_search_side(target_side, mode, &files);
            if let Some(pos) = self
                .search_inputs
                .diff_search
                .side_state(target_side)
                .active_match_position()
                && self
                    .search_inputs
                    .diff_search
                    .should_scroll_to_line(pos.line())
            {
                self.search_inputs.diff_search.viewport_anchor_line = Some(pos.line());
                if blame_enabled {
                    self.file_tree_diff
                        .blame_scroll
                        .scroll_to_item(pos.line().saturating_sub(1), ScrollStrategy::Center);
                } else {
                    state.update(cx, |state, cx| state.scroll_to_line(pos, cx));
                }
            }
            target_side
        } else {
            gpui_kit::component::diff::DiffSide::Modified
        };

        let target_input = match target_side {
            gpui_kit::component::diff::DiffSide::Original => {
                self.search_inputs.diff_search_left_input.clone()
            }
            gpui_kit::component::diff::DiffSide::Modified => {
                self.search_inputs.diff_search_right_input.clone()
            }
        };
        Self::focus_and_select_all_input(target_input, window, cx);
        cx.notify();
    }

    pub(crate) fn toggle_diff_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_showing_file_preview_editor(cx) {
            self.open_diff_search(window, cx);
            return;
        }
        if self.search_inputs.diff_search.is_any_open() {
            self.close_all_diff_searches(window, cx);
        } else {
            self.open_diff_search(window, cx);
        }
    }

    pub(crate) fn close_diff_search_side(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side_state = self.search_inputs.diff_search.side_state_mut(side);
        if !side_state.open {
            return;
        }
        side_state.open = false;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn close_focused_diff_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(side) = self.focused_diff_search_side(window, cx) {
            self.close_diff_search_side(side, window, cx);
        } else {
            self.close_all_diff_searches(window, cx);
        }
    }

    pub(crate) fn close_all_diff_searches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search_inputs.diff_search.is_any_open() {
            return;
        }
        self.search_inputs.diff_search.left.open = false;
        self.search_inputs.diff_search.right.open = false;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn set_diff_search_query(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        query: String,
        cx: &mut Context<Self>,
    ) {
        const DIFF_SEARCH_DEBOUNCE_MS: u64 = 200;
        if self.search_inputs.diff_search.side_state(side).query == query {
            return;
        }
        let state = self.search_inputs.diff_search.side_state_mut(side);
        state.query = query.clone();
        state.active_index = None;
        let side_ix = match side {
            gpui_kit::component::diff::DiffSide::Original => 0,
            gpui_kit::component::diff::DiffSide::Modified => 1,
        };
        self.search_inputs.diff_search_debounce_gen[side_ix] =
            self.search_inputs.diff_search_debounce_gen[side_ix].wrapping_add(1);
        let debounce_gen = self.search_inputs.diff_search_debounce_gen[side_ix];
        if cfg!(test) || query.is_empty() {
            self.search_inputs.diff_search_pending[side_ix] = false;
            self.recompute_and_scroll_diff_search(side, cx);
            return;
        }
        self.search_inputs.diff_search_pending[side_ix] = true;
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(DIFF_SEARCH_DEBOUNCE_MS))
                .await;
            app.update(cx, |app, cx| {
                if app.search_inputs.diff_search_debounce_gen[side_ix] == debounce_gen {
                    app.recompute_and_scroll_diff_search(side, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn toggle_diff_search_case(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        cx: &mut Context<Self>,
    ) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.case_sensitive = !opts.case_sensitive;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    pub(crate) fn toggle_diff_search_word(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        cx: &mut Context<Self>,
    ) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.whole_word = !opts.whole_word;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    pub(crate) fn toggle_diff_search_regex(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        cx: &mut Context<Self>,
    ) {
        let opts = &mut self.search_inputs.diff_search.side_state_mut(side).options;
        opts.regex = !opts.regex;
        self.recompute_and_scroll_diff_search(side, cx);
    }

    fn recompute_and_scroll_diff_search(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        cx: &mut Context<Self>,
    ) {
        let side_ix = match side {
            gpui_kit::component::diff::DiffSide::Original => 0,
            gpui_kit::component::diff::DiffSide::Modified => 1,
        };
        self.search_inputs.diff_search_pending[side_ix] = false;
        if self.is_showing_structured_conflict(cx)
            && let (Some(path), Some(model)) = (
                self.active_conflict_path(cx),
                self.file_tree_diff.conflict_model.as_ref(),
            )
        {
            self.search_inputs
                .diff_search
                .sync_for_conflict_model(&path, model);
            self.search_inputs
                .diff_search
                .recompute_search_side(side, DiffMode::Split, &[]);
            if let Some(pos) = self
                .search_inputs
                .diff_search
                .side_state(side)
                .active_match_position()
            {
                self.search_inputs.diff_search.viewport_anchor_line = Some(pos.line());
                self.scroll_conflict_side_to_line(pos.side(), pos.line());
            }
            cx.notify();
            return;
        }
        let patch = self.active_diff_patch(cx);
        let blame_enabled = self.file_tree_diff.diff_blame_enabled;
        if let Some(state) = self.active_diff_state(cx) {
            let mode = if blame_enabled {
                DiffMode::Unified
            } else {
                state.read(cx).mode()
            };
            let fp = ui::files_fingerprint_fast(
                state.read(cx).files(),
                patch.as_deref().map(String::as_str),
            );
            let files = state.read(cx).files().to_vec();
            self.search_inputs.diff_search.sync_for_files(
                fp,
                mode,
                patch.as_deref().map(String::as_str),
                &files,
            );
            self.search_inputs
                .diff_search
                .recompute_search_side(side, mode, &files);
            if let Some(pos) = self
                .search_inputs
                .diff_search
                .side_state(side)
                .active_match_position()
            {
                self.search_inputs.diff_search.viewport_anchor_line = Some(pos.line());
                if blame_enabled {
                    self.file_tree_diff
                        .blame_scroll
                        .scroll_to_item(pos.line().saturating_sub(1), ScrollStrategy::Center);
                } else {
                    state.update(cx, |state, cx| state.scroll_to_line(pos, cx));
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn step_diff_search_side(
        &mut self,
        side: gpui_kit::component::diff::DiffSide,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        let side_ix = match side {
            gpui_kit::component::diff::DiffSide::Original => 0,
            gpui_kit::component::diff::DiffSide::Modified => 1,
        };
        if self.search_inputs.diff_search_pending[side_ix] {
            self.search_inputs.diff_search_debounce_gen[side_ix] =
                self.search_inputs.diff_search_debounce_gen[side_ix].wrapping_add(1);
            self.recompute_and_scroll_diff_search(side, cx);
            return;
        }
        if let Some(pos) = self
            .search_inputs
            .diff_search
            .step_search_side(side, forward)
        {
            self.search_inputs.diff_search.viewport_anchor_line = Some(pos.line());
            if self.is_showing_structured_conflict(cx) {
                self.scroll_conflict_side_to_line(pos.side(), pos.line());
            } else if self.file_tree_diff.diff_blame_enabled {
                self.file_tree_diff
                    .blame_scroll
                    .scroll_to_item(pos.line().saturating_sub(1), ScrollStrategy::Center);
            } else if let Some(state) = self.active_diff_state(cx) {
                state.update(cx, |state, cx| state.scroll_to_line(pos, cx));
            }
            cx.notify();
        }
    }

    pub(crate) fn step_focused_diff_search(
        &mut self,
        forward: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let side = self
            .focused_diff_search_side(window, cx)
            .unwrap_or(self.search_inputs.diff_search.active_side);
        self.step_diff_search_side(side, forward, cx);
    }

    pub(crate) fn diff_select_next_occurrence(&mut self, cx: &mut Context<Self>) {
        if !self.is_showing_text_diff(cx) {
            return;
        }
        if self.is_showing_structured_conflict(cx)
            && let (Some(path), Some(model)) = (
                self.active_conflict_path(cx),
                self.file_tree_diff.conflict_model.as_ref(),
            )
        {
            self.search_inputs
                .diff_search
                .sync_for_conflict_model(&path, model);
            let selected = self.search_inputs.diff_search.selection_term.clone();
            let (changed, scroll_pos) = self.search_inputs.diff_search.select_next_occurrence(
                &selected,
                None,
                DiffMode::Split,
                &[],
            );
            if changed {
                if let Some(pos) = scroll_pos {
                    self.scroll_conflict_side_to_line(pos.side(), pos.line());
                }
                cx.notify();
            }
            return;
        }
        let patch = self.active_diff_patch(cx);
        let Some(state) = self.active_diff_state(cx) else {
            return;
        };
        let mode = state.read(cx).mode();
        let selected = state.read(cx).selected_text(cx);
        let selected_side_hint = state.read(cx).selected_lines().map(|r| r.side());
        let fp = ui::files_fingerprint_fast(
            state.read(cx).files(),
            patch.as_deref().map(String::as_str),
        );
        let files = state.read(cx).files().to_vec();
        self.search_inputs.diff_search.sync_for_files(
            fp,
            mode,
            patch.as_deref().map(String::as_str),
            &files,
        );
        let (changed, scroll_pos) = self.search_inputs.diff_search.select_next_occurrence(
            &selected,
            selected_side_hint,
            mode,
            &files,
        );
        if changed {
            if let Some(pos) = scroll_pos {
                state.update(cx, |state, cx| state.scroll_to_line(pos, cx));
            }
            cx.notify();
        }
    }

    pub(crate) fn clear_diff_multi_selection(&mut self, cx: &mut Context<Self>) {
        if self.search_inputs.diff_search.clear_multi_selection() {
            cx.notify();
        }
    }

    pub(crate) fn select_sidebar_panel(
        &mut self,
        panel: settings::SidebarPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (tab_id, worktree, was_collapsed) = {
            let tab_ref = tab.read(cx);
            (
                tab_ref.id,
                tab_ref.active_worktree.clone(),
                tab_ref.is_sidebar_collapsed(),
            )
        };
        let next_collapsed = if was_collapsed {
            false
        } else {
            self.active_sidebar_panel == panel
        };
        self.active_sidebar_panel = panel;
        self.sidebar_panel_overrides
            .insert((tab_id, worktree), panel);
        self.settings_form.settings.dock.left_collapsed = next_collapsed;
        self.save_settings();

        tab.update(cx, |tab, cx| {
            tab.set_sidebar_collapsed(next_collapsed);
            cx.notify();
        });
        let width = self.sidebar_expanded_width;
        self.workspace_dock
            .set_sidebar_width(next_collapsed, width, window, cx);

        if !next_collapsed && panel == settings::SidebarPanel::FileTree {
            if !tab.read(cx).repo_files_loaded() && !tab.read(cx).repo_files_loading() {
                self.load_repo_files(tab, cx);
            } else {
                self.sync_repo_file_tree(cx);
            }
        } else {
            if !next_collapsed
                && panel == settings::SidebarPanel::Worktrees
                && tab
                    .read(cx)
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.worktrees.len() > 1)
            {
                self.refresh_tab_scoped(
                    tab,
                    githunk_git_core::WatchScope::WORKTREES_META,
                    true,
                    cx,
                );
            }
            self.sidebar_view.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    pub(crate) fn load_repo_files(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some((id, context, worktree, generation)) = tab.update(cx, |tab, cx| {
            if tab.repo_files_loading() {
                return None;
            }
            let context = tab.snapshot.as_ref()?.context.clone();
            tab.set_repo_files_loading(true);
            cx.notify();
            Some((tab.id, context, tab.active_worktree.clone(), tab.generation))
        }) else {
            return;
        };
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                move || githunk_git_core::list_repository_files(&cli, &context),
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree || tab.generation != generation {
                        tab.set_repo_files_loading(false);
                        return;
                    }
                    match result {
                        Ok(files) => {
                            tab.set_repo_files(files);
                            cx.notify();
                        }
                        Err(error) => {
                            tab.set_repo_files_loading(false);
                            tab.error = Some(error.to_string());
                            cx.notify();
                        }
                    }
                });
                app.sync_repo_file_tree(cx);
            });
        })
        .detach();
    }

    pub(crate) fn sync_repo_file_tree(&mut self, cx: &mut Context<Self>) {
        const REPO_FILE_TREE_ASYNC_THRESHOLD: usize = 2_000;
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (id, worktree, files_len) = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone(), tab.repo_files().len())
        };
        let view = self.file_tree_diff.repo_file_tree_view;
        let query = self.search_inputs.repo_files_search_query.clone();
        let options = self.search_inputs.repo_files_search_options;
        let revision = (id, worktree, files_len, view, query.clone(), options);
        if self.file_tree_diff.repo_file_tree_revision.as_ref() == Some(&revision) {
            return;
        }
        self.file_tree_diff.repo_file_tree_revision = Some(revision.clone());
        let files = tab.read(cx).repo_files_arc();
        if cfg!(test) || files_len <= REPO_FILE_TREE_ASYNC_THRESHOLD {
            match githunk_file_tree::build_repo_file_items_with_options(
                &files,
                &self.file_tree_diff.repo_file_expanded_items,
                view,
                &query,
                options,
            ) {
                Ok(items) => {
                    self.search_inputs.repo_files_search_error = None;
                    self.file_tree_diff.repo_files_all_expanded =
                        githunk_file_tree::repo_items_all_expanded(
                            &files,
                            &self.file_tree_diff.repo_file_expanded_items,
                        );
                    self.file_tree_diff.repo_file_tree.update(cx, |tree, cx| {
                        tree.set_items(items, cx);
                    });
                }
                Err(err) => {
                    self.search_inputs.repo_files_search_error = Some(err);
                    self.file_tree_diff.repo_file_tree.update(cx, |tree, cx| {
                        tree.set_items(Vec::new(), cx);
                    });
                }
            }
            cx.notify();
            return;
        }
        let expanded = self.file_tree_diff.repo_file_expanded_items.clone();
        let slot = self.git_slots.repo_file_tree.clone();
        cx.spawn(async move |app, cx| {
            let Some(prepared) = run_git_latest(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                &slot,
                move || {
                    githunk_file_tree::prepare_repo_file_tree_with_options(
                        &files, &expanded, view, &query, options,
                    )
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                if app.file_tree_diff.repo_file_tree_revision.as_ref() != Some(&revision) {
                    return;
                }
                match prepared {
                    Ok(prepared) => {
                        app.search_inputs.repo_files_search_error = None;
                        let all_expanded = prepared.all_expanded;
                        let items = prepared.into_tree_items();
                        app.file_tree_diff.repo_files_all_expanded = all_expanded;
                        app.file_tree_diff.repo_file_tree.update(cx, |tree, cx| {
                            tree.set_items(items, cx);
                        });
                    }
                    Err(err) => {
                        app.search_inputs.repo_files_search_error = Some(err);
                        app.file_tree_diff.repo_file_tree.update(cx, |tree, cx| {
                            tree.set_items(Vec::new(), cx);
                        });
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn ensure_repo_files_status_maps(
        &mut self,
        cx: &Context<Self>,
    ) -> Arc<ui::ChangeStatusMaps> {
        let Some(tab) = self.active_tab() else {
            self.file_tree_diff.repo_files_status_revision = None;
            self.file_tree_diff.repo_files_status_maps = Arc::default();
            return Arc::clone(&self.file_tree_diff.repo_files_status_maps);
        };
        let revision = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone(), tab.generation)
        };
        if self.file_tree_diff.repo_files_status_revision.as_ref() != Some(&revision) {
            let maps = ui::build_change_status_maps(tab.read(cx).changes());
            self.file_tree_diff.repo_files_status_maps = Arc::new(maps);
            self.file_tree_diff.repo_files_status_revision = Some(revision);
        }
        Arc::clone(&self.file_tree_diff.repo_files_status_maps)
    }

    pub(crate) fn set_repo_file_tree_view(
        &mut self,
        view: ui::FileTreeView,
        cx: &mut Context<Self>,
    ) {
        if self.file_tree_diff.repo_file_tree_view == view {
            return;
        }
        self.file_tree_diff.repo_file_tree_view = view;
        self.file_tree_diff.repo_file_tree_revision = None;
        self.sync_repo_file_tree(cx);
    }

    pub(crate) fn set_all_repo_file_items_expanded(
        &mut self,
        expanded: bool,
        cx: &mut Context<Self>,
    ) {
        if expanded {
            if let Some(tab) = self.active_tab() {
                self.file_tree_diff.repo_file_expanded_items =
                    githunk_file_tree::repo_file_expansion_ids(tab.read(cx).repo_files());
            }
        } else {
            self.file_tree_diff.repo_file_expanded_items.clear();
        }
        self.file_tree_diff.repo_file_tree_revision = None;
        self.sync_repo_file_tree(cx);
    }

    pub(crate) fn set_repo_files_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        const REPO_FILES_SEARCH_DEBOUNCE_MS: u64 = 250;
        if self.search_inputs.repo_files_search_query == query {
            return;
        }
        self.search_inputs.repo_files_search_query = query.clone();
        self.file_tree_diff.repo_file_tree_revision = None;
        self.search_inputs.repo_files_search_debounce_gen = self
            .search_inputs
            .repo_files_search_debounce_gen
            .wrapping_add(1);
        let debounce_gen = self.search_inputs.repo_files_search_debounce_gen;
        if cfg!(test) || query.trim().is_empty() {
            self.sync_repo_file_tree(cx);
            return;
        }
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(REPO_FILES_SEARCH_DEBOUNCE_MS))
                .await;
            app.update(cx, |app, cx| {
                if app.search_inputs.repo_files_search_debounce_gen == debounce_gen {
                    app.sync_repo_file_tree(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn set_repo_files_search_options(
        &mut self,
        options: githunk_git_core::SearchOptions,
        cx: &mut Context<Self>,
    ) {
        if self.search_inputs.repo_files_search_options == options {
            return;
        }
        self.search_inputs.repo_files_search_options = options;
        self.file_tree_diff.repo_file_tree_revision = None;
        self.sync_repo_file_tree(cx);
    }

    pub(crate) fn open_repo_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.reset_blame_view();
        self.reset_code_pointer_state();
        self.file_tree_diff.file_history_range = None;
        self.file_tree_diff.file_history_expanded_oid = None;
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.file_tree_diff.file_preview_editor_key = None;
        let Some((id, context, worktree, generation, preview_generation)) =
            tab.update(cx, |tab, cx| {
                let context = tab.snapshot.as_ref()?.context.clone();
                let preview_generation = tab.open_file_preview(path.clone());
                tab.error = None;
                cx.notify();
                Some((
                    tab.id,
                    context,
                    tab.active_worktree.clone(),
                    tab.generation,
                    preview_generation,
                ))
            })
        else {
            return;
        };
        cx.notify();
        let slot = self.git_slots.file_preview.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let path_for_load = path.clone();
            let Some(result) = run_git_latest(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                &slot,
                move || {
                    githunk_git_core::load_repo_file_content(&context, &path_for_load)
                        .map_err(|err| err.to_string())
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.generation != generation || tab.active_worktree != worktree {
                        return;
                    }
                    match result {
                        Ok(preview) => {
                            tab.apply_file_preview(preview_generation, preview);
                        }
                        Err(error) => {
                            tab.error = Some(error);
                        }
                    }
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_interactive_rebase(
        &mut self,
        tab: Entity<RepoTab>,
        base_oid: [u8; 20],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let base_hex = githunk_git_core::oid_hex(&base_oid);
        let cli = self.cli.clone();
        let app = cx.entity();
        let window_handle = window.window_handle();
        tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("rebase.loading_plan").to_string());
            tab.error = None;
            cx.notify();
        });
        cx.spawn(async move |_, cx| {
            let base_for_load = base_hex.clone();
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || githunk_git_core::load_rebase_plan(&cli, &context, &base_for_load),
            )
            .await
            else {
                return;
            };
            let _ = window_handle.update(cx, |_, window, cx| {
                app.update(cx, |app, cx| {
                    let Some(current) = app.repository_tab(id, cx) else {
                        return;
                    };
                    if current.read(cx).active_worktree != worktree {
                        return;
                    }
                    current.update(cx, |tab, cx| {
                        tab.busy = None;
                        cx.notify();
                    });
                    match result {
                        Ok(items) => {
                            let app_weak = cx.weak_entity();
                            let tab_for_submit = current.clone();
                            ui::open_interactive_rebase_dialog(
                                base_hex,
                                items,
                                std::rc::Rc::new(move |base, plan, cx| {
                                    app_weak
                                        .update(cx, |app, cx| {
                                            app.execute_interactive_rebase_plan(
                                                tab_for_submit.clone(),
                                                base,
                                                plan,
                                                cx,
                                            );
                                        })
                                        .ok();
                                }),
                                window,
                                cx,
                            );
                        }
                        Err(err) => {
                            current.update(cx, |tab, cx| {
                                tab.error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                });
            });
        })
        .detach();
    }

    pub(crate) fn execute_interactive_rebase_plan(
        &mut self,
        tab: Entity<RepoTab>,
        base_oid: String,
        plan: Vec<githunk_git_core::RebasePlanItem>,
        cx: &mut Context<Self>,
    ) {
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("rebase.running").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || {
                    githunk_executor::MutationGate::global().with_write(&context.common_dir, || {
                        githunk_git_core::execute_interactive_rebase(
                            &cli,
                            &context,
                            Some(&base_oid),
                            &plan,
                        )
                    })
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed(
                                "git",
                                "interactive-rebase",
                                "completed".to_string(),
                                started,
                            );
                            tab.notice = Some(t!("rebase.completed").to_string());
                            tab.finish_operation(operation_generation)
                        }
                        Err(err) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "interactive-rebase",
                                err.to_string(),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return false;
                            }
                            tab.error = Some(err.to_string());
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                } else {
                    app.refresh_tab(current, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn continue_rebase_tab(&mut self, tab: &Entity<RepoTab>, cx: &mut Context<Self>) {
        self.run_rebase_step(tab.clone(), false, cx);
    }

    pub(crate) fn skip_rebase_tab(&mut self, tab: &Entity<RepoTab>, cx: &mut Context<Self>) {
        self.run_rebase_step(tab.clone(), true, cx);
    }

    fn run_rebase_step(&mut self, tab: Entity<RepoTab>, skip: bool, cx: &mut Context<Self>) {
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let busy_label = if skip {
            t!("rebase.skipping").to_string()
        } else {
            t!("rebase.continuing").to_string()
        };
        let done_label = if skip {
            t!("rebase.skipped").to_string()
        } else {
            t!("rebase.continued").to_string()
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(busy_label);
            tab.active_toolbar_op = Some(if skip {
                state::ActiveToolbarOperation::SkipRebase
            } else {
                state::ActiveToolbarOperation::ContinueRebase
            });
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || {
                    githunk_executor::MutationGate::global().with_write(&context.common_dir, || {
                        if skip {
                            githunk_git_core::skip_rebase(&cli, &context)
                        } else {
                            githunk_git_core::continue_rebase(&cli, &context)
                        }
                    })
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return false;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => {
                            tab.notice = Some(done_label);
                            cx.notify();
                            true
                        }
                        Err(err) => {
                            tab.error = Some(err.to_string());
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.pet_git_event(githunk_pet::PetGitEvent::RebaseSuccess, cx);
                }
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }

    pub(crate) fn ensure_reflog_loaded(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            self.bottom_panel.reflog_entries.clear();
            self.bottom_panel.reflog_error = None;
            self.bottom_panel.reflog_loading = false;
            self.bottom_panel.reflog_loaded_scope = None;
            return;
        };
        let Some((id, context, worktree, generation)) = tab.read(cx).snapshot.as_ref().map(|s| {
            let tab_ref = tab.read(cx);
            (
                tab_ref.id,
                s.context.clone(),
                tab_ref.active_worktree.clone(),
                tab_ref.generation,
            )
        }) else {
            return;
        };
        let scope = (id, worktree.clone(), generation);
        if !force
            && (self.bottom_panel.reflog_loading
                || self.bottom_panel.reflog_loaded_scope.as_ref() == Some(&scope))
        {
            return;
        }
        self.bottom_panel.reflog_loading = true;
        self.bottom_panel.reflog_error = None;
        self.bottom_panel.reflog_loaded_scope = Some(scope.clone());
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                move || githunk_git_core::load_reflog(&context, &cli, 100),
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                if app.bottom_panel.reflog_loaded_scope.as_ref() != Some(&scope) {
                    return;
                }
                app.bottom_panel.reflog_loading = false;
                match result {
                    Ok(entries) => {
                        app.bottom_panel.reflog_entries = entries;
                        app.bottom_panel.reflog_error = None;
                    }
                    Err(err) => {
                        app.bottom_panel.reflog_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn recover_reflog_entry(
        &mut self,
        oid: [u8; 20],
        action: ui::ReflogRecoveryAction,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("reflog.recovering").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let oid_hex = githunk_git_core::oid_hex(&oid);
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || {
                    githunk_executor::MutationGate::global().with_write(&context.common_dir, || {
                        match action {
                            ui::ReflogRecoveryAction::Checkout => {
                                checkout_commit(&cli, &context, &oid_hex)
                            }
                            ui::ReflogRecoveryAction::CreateBranch(name) => {
                                create_branch(&cli, &context, &name, &oid_hex)
                            }
                            ui::ReflogRecoveryAction::ResetMixed => {
                                reset_commit(&cli, &context, &oid_hex, ResetMode::Mixed)
                            }
                        }
                    })
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => {
                            tab.notice = Some(t!("reflog.recovered").to_string());
                            app.bottom_panel.reflog_loaded_scope = None;
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
                if app.bottom_panel.bottom_panel_tab == BottomPanelTab::Reflog
                    && !app.bottom_panel.log_panel_minimized
                {
                    app.ensure_reflog_loaded(true, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn start_bisect_good(
        &mut self,
        tab: Entity<RepoTab>,
        good_oid: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("bisect.starting").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let good_hex = githunk_git_core::oid_hex(&good_oid);
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || {
                    githunk_executor::MutationGate::global().with_write(&context.common_dir, || {
                        githunk_git_core::bisect_start(&cli, &context, "HEAD", &good_hex)
                    })
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut bisect_event: Option<githunk_pet::PetGitEvent> = None;
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(msg) => {
                            let is_found =
                                msg.to_ascii_lowercase().contains("is the first bad commit");
                            bisect_event = Some(if is_found {
                                githunk_pet::PetGitEvent::BisectFound
                            } else {
                                githunk_pet::PetGitEvent::BisectMarked
                            });
                            let summary = msg.lines().next().unwrap_or("").to_owned();
                            tab.notice = Some(summary.clone());
                            app.graph_ui.bisect_last_message = Some(summary);
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                if let Some(event) = bisect_event {
                    app.pet_git_event(event, cx);
                }
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }

    pub(crate) fn bisect_mark_active(
        &mut self,
        mark: githunk_git_core::BisectMark,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("bisect.marking").to_string());
            tab.active_toolbar_op = Some(match mark {
                githunk_git_core::BisectMark::Good => state::ActiveToolbarOperation::BisectGood,
                githunk_git_core::BisectMark::Bad => state::ActiveToolbarOperation::BisectBad,
                githunk_git_core::BisectMark::Skip => state::ActiveToolbarOperation::BisectSkip,
            });
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || {
                    githunk_executor::MutationGate::global().with_write(&context.common_dir, || {
                        githunk_git_core::bisect_mark(&cli, &context, mark)
                    })
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut bisect_event: Option<githunk_pet::PetGitEvent> = None;
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(msg) => {
                            let is_found =
                                msg.to_ascii_lowercase().contains("is the first bad commit");
                            bisect_event = Some(if is_found {
                                githunk_pet::PetGitEvent::BisectFound
                            } else {
                                githunk_pet::PetGitEvent::BisectMarked
                            });
                            let summary = msg.lines().next().unwrap_or("").to_owned();
                            tab.notice = Some(summary.clone());
                            app.graph_ui.bisect_last_message = Some(summary);
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                if let Some(event) = bisect_event {
                    app.pet_git_event(event, cx);
                }
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }

    pub(crate) fn bisect_reset_active(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("bisect.resetting").to_string());
            tab.active_toolbar_op = Some(state::ActiveToolbarOperation::BisectReset);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || {
                    githunk_executor::MutationGate::global().with_write(&context.common_dir, || {
                        githunk_git_core::bisect_reset(&cli, &context)
                    })
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => {
                            app.graph_ui.bisect_last_message = None;
                            tab.notice = Some(t!("bisect.reset_done").to_string());
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }

    pub(crate) fn render_bisect_banner(
        &self,
        tab: &Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tab_ref = tab.read(cx);
        let snapshot = tab_ref.snapshot.as_ref()?;
        if !snapshot.bisect_in_progress {
            return None;
        }
        let head_short = tab_ref
            .snapshot
            .as_ref()
            .and_then(|s| s.head)
            .map(|oid| githunk_git_core::oid_hex(&oid)[..7].to_owned())
            .unwrap_or_else(|| "HEAD".to_owned());
        let busy = tab_ref.busy.is_some();
        let active_op = tab_ref.active_toolbar_op;
        let colors = cx.theme().colors;
        let detail = self.graph_ui.bisect_last_message.clone();
        Some(
            div()
                .debug_selector(|| "graph-bisect-banner".into())
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .py_1p5()
                .px_3()
                .bg(colors.warning.opacity(0.12))
                .border_b_1()
                .border_color(colors.border)
                .text_xs()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.warning)
                        .child(t!("bisect.banner_title", oid = head_short).to_string()),
                )
                .when_some(detail, |row, msg| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(colors.muted_foreground)
                            .child(msg),
                    )
                })
                .when(self.graph_ui.bisect_last_message.is_none(), |row| {
                    row.child(div().flex_1())
                })
                .child(
                    Button::new("bisect-mark-good")
                        .label(t!("bisect.good").to_string())
                        .secondary()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectGood))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_mark_active(githunk_git_core::BisectMark::Good, cx);
                        })),
                )
                .child(
                    Button::new("bisect-mark-bad")
                        .label(t!("bisect.bad").to_string())
                        .danger()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectBad))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_mark_active(githunk_git_core::BisectMark::Bad, cx);
                        })),
                )
                .child(
                    Button::new("bisect-mark-skip")
                        .label(t!("bisect.skip").to_string())
                        .ghost()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectSkip))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_mark_active(githunk_git_core::BisectMark::Skip, cx);
                        })),
                )
                .child(
                    Button::new("bisect-reset")
                        .label(t!("bisect.reset").to_string())
                        .ghost()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectReset))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_reset_active(cx);
                        })),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn apply_conventional_commit_preset(&mut self, kind: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        tab.update(cx, |tab, cx| {
            let (summary, description) = ui::split_commit_message(tab.commit_message());
            let next_summary = ui::apply_conventional_commit_type(&summary, kind);
            let joined = ui::join_commit_message(&next_summary, &description);
            tab.set_commit_message(joined);
            cx.notify();
        });
        cx.notify();
    }

    pub(crate) fn load_commit_template_into_box(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::DiffAndMetadata,
                move || githunk_git_core::load_commit_template(&cli, &context),
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree {
                        return;
                    }
                    match result {
                        Ok(Some(template)) => {
                            tab.set_commit_message(template);
                            tab.notice = Some(t!("commit.template_loaded").to_string());
                        }
                        Ok(None) => {
                            tab.notice = Some(t!("commit.template_missing").to_string());
                        }
                        Err(err) => {
                            tab.error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn delete_local_tag_tab(
        &mut self,
        tab: Entity<RepoTab>,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        self.run_tag_delete_op(tab, tag, None, false, cx);
    }

    pub(crate) fn delete_remote_tag_tab(
        &mut self,
        tab: Entity<RepoTab>,
        remote: String,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        self.run_tag_delete_op(tab, tag, Some(remote), false, cx);
    }

    pub(crate) fn delete_tag_everywhere_tab(
        &mut self,
        tab: Entity<RepoTab>,
        remote: String,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        self.run_tag_delete_op(tab, tag, Some(remote), true, cx);
    }

    fn run_tag_delete_op(
        &mut self,
        tab: Entity<RepoTab>,
        tag: String,
        remote: Option<String>,
        delete_local_too: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let busy_label = if remote.is_some() {
            t!("commit_menu.deleting_remote_tag").to_string()
        } else {
            t!("sidebar_menu.deleting_tag").to_string()
        };
        let done_label = match (&remote, delete_local_too) {
            (Some(_), true) => t!("commit_menu.tag_deleted_everywhere", name = &tag).to_string(),
            (Some(remote), false) => t!(
                "commit_menu.remote_tag_deleted",
                name = &tag,
                remote = remote
            )
            .to_string(),
            (None, _) => t!("sidebar_menu.tag_deleted", name = &tag).to_string(),
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(busy_label);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let Some(result) = run_git_task(
                cx,
                githunk_executor::GitExecutorPool::Interactive,
                move || {
                    githunk_executor::MutationGate::global().with_write(&context.common_dir, || {
                        match (remote.as_deref(), delete_local_too) {
                            (Some(remote), true) => {
                                githunk_git_core::delete_remote_tag(&cli, &context, remote, &tag)?;
                                githunk_git_core::delete_tag(&cli, &context, &tag)
                            }
                            (Some(remote), false) => {
                                githunk_git_core::delete_remote_tag(&cli, &context, remote, &tag)
                            }
                            (None, _) => githunk_git_core::delete_tag(&cli, &context, &tag),
                        }
                    })
                },
            )
            .await
            else {
                return;
            };
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => tab.notice = Some(done_label),
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }
}

fn first_conflict_marker_offset(text: &str) -> Option<usize> {
    if text.starts_with("<<<<<<<") {
        Some(0)
    } else {
        text.find("\n<<<<<<<").map(|ix| ix + 1)
    }
}

fn scroll_diff_to_first_change(state: &mut DiffState, patch: &str, cx: &mut Context<DiffState>) {
    if let Some(pos) = ui::first_diff_change_position(patch, state.files()) {
        let lead_line = pos.line().saturating_sub(3).max(1);
        let lead_pos = gpui_kit::component::diff::DiffLinePosition::new(
            pos.path().clone(),
            pos.side(),
            lead_line,
        );
        if state.has_line(&lead_pos) {
            state.scroll_to_line(lead_pos, cx);
        } else {
            state.scroll_to_line(pos, cx);
        }
    } else {
        state.next_change(cx);
    }
}

pub(crate) fn load_worktree_changes_diff(
    context: &githunk_git_core::RepoContext,
    target: &ActiveDiff,
    changes: &[FileChange],
    staged: bool,
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    if changes.len() == 1 && changes[0].is_conflict() {
        let change = &changes[0];
        if let Some(submodule_diff) =
            githunk_git_core::load_submodule_conflict_diff(context, &change.path)
                .map_err(|error| error.to_string())?
        {
            return combine_change_diffs(target, vec![submodule_diff]);
        }
        let preview = githunk_git_core::load_repo_file_content(context, &change.path)
            .map_err(|error| error.to_string())?;
        if let githunk_git_core::RepoFilePreviewContent::Text { text, .. } = preview.content {
            let stages = githunk_git_core::load_conflict_stages(context, &change.path).ok();
            let path_str = change.path.display().to_string();
            let display_text = ensure_display_trailing_newline(&text);
            let diff_file = match DiffFile::parse_conflicts(path_str.clone(), display_text.as_ref())
            {
                Ok(parsed) if !parsed.conflicts().is_empty() => {
                    apply_extra_language_override(parsed)
                }
                _ => apply_extra_language_override(DiffFile::unchanged(
                    path_str,
                    display_text.as_ref(),
                )),
            };
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hasher::write(&mut hasher, change.path.as_os_str().as_encoded_bytes());
            std::hash::Hasher::write(&mut hasher, text.as_bytes());
            return Ok((
                FileDiff {
                    path: target.path().to_path_buf(),
                    rows: Arc::new(Vec::new()),
                    patch: Arc::new(String::new()),
                    full_patch: Arc::new(String::new()),
                    added: 0,
                    removed: 0,
                    fingerprint: std::hash::Hasher::finish(&hasher),
                    submodule: None,
                    image: None,
                    markdown_preview: None,
                    markdown_before: None,
                    conflict_stages: stages,
                },
                vec![diff_file],
            ));
        }
    }
    let diffs = githunk_git_core::load_worktree_file_diffs(context, changes, staged)
        .map_err(|error| error.to_string())?;
    combine_change_diffs(target, diffs)
}

pub(crate) fn load_commit_changes_diff(
    context: &githunk_git_core::RepoContext,
    oid: &[u8; 20],
    target: &ActiveDiff,
    changes: &[FileChange],
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    let diffs = githunk_git_core::load_commit_file_diffs(context, oid, changes)
        .map_err(|error| error.to_string())?;
    combine_change_diffs(target, diffs)
}

pub(crate) fn load_comparison_changes_diff(
    context: &githunk_git_core::RepoContext,
    target: Comparison,
    path: &Path,
    changes: &[FileChange],
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    let diffs = match target {
        Comparison::Commits(pair) => {
            githunk_git_core::load_commit_pair_file_diffs(context, pair, changes)
        }
        Comparison::Worktree { oid } => {
            githunk_git_core::load_commit_worktree_file_diffs(context, &oid, changes)
        }
    }
    .map_err(|error| error.to_string())?;
    combine_change_diffs(
        &ActiveDiff::Comparison {
            comparison: target,
            path: path.to_path_buf(),
        },
        diffs,
    )
}

pub(crate) fn combine_change_diffs(
    target: &ActiveDiff,
    mut diffs: Vec<FileDiff>,
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    if diffs.len() == 1 {
        let mut diff = diffs.pop().expect("single diff");
        let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hasher::write(
            &mut fingerprint,
            target.path().as_os_str().as_encoded_bytes(),
        );
        std::hash::Hasher::write(&mut fingerprint, diff.path.as_os_str().as_encoded_bytes());
        std::hash::Hasher::write(&mut fingerprint, &[0]);
        std::hash::Hasher::write(&mut fingerprint, diff.patch.as_bytes());
        if diff.full_patch.is_empty() {
            diff.full_patch = Arc::clone(&diff.patch);
        }
        let parse_source = if diff.full_patch.trim().is_empty() {
            diff.patch.as_str()
        } else {
            diff.full_patch.as_str()
        };
        let files = if parse_source.trim().is_empty() {
            Vec::new()
        } else {
            let display_patch = strip_no_newline_markers_for_display(parse_source);
            DiffFile::parse(display_patch.as_ref())
                .map_err(|error| t!("commit.cannot_parse_diff", error = error).to_string())?
                .into_iter()
                .map(apply_extra_language_override)
                .collect()
        };
        diff.path = target.path().to_path_buf();
        diff.fingerprint = std::hash::Hasher::finish(&fingerprint);
        diff.conflict_stages = None;
        return Ok((diff, files));
    }
    let mut patch = String::new();
    let mut full_patch = String::new();
    let mut rows = Vec::new();
    let mut added = 0;
    let mut removed = 0;
    let mut submodule = None;
    let mut image = None;
    let mut markdown_preview = None;
    let mut markdown_before = None;
    let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hasher::write(
        &mut fingerprint,
        target.path().as_os_str().as_encoded_bytes(),
    );
    for diff in diffs {
        std::hash::Hasher::write(&mut fingerprint, diff.path.as_os_str().as_encoded_bytes());
        std::hash::Hasher::write(&mut fingerprint, &[0]);
        std::hash::Hasher::write(&mut fingerprint, diff.patch.as_bytes());
        if !patch.is_empty() && !patch.ends_with('\n') {
            patch.push('\n');
        }
        patch.push_str(&diff.patch);
        let source_full = if diff.full_patch.is_empty() {
            diff.patch.as_str()
        } else {
            diff.full_patch.as_str()
        };
        if !full_patch.is_empty() && !full_patch.ends_with('\n') {
            full_patch.push('\n');
        }
        full_patch.push_str(source_full);
        rows.extend(diff.rows.iter().cloned());
        added += diff.added;
        removed += diff.removed;
        if submodule.is_none() {
            submodule = diff.submodule;
        }
        if image.is_none() {
            image = diff.image;
        }
        if markdown_preview.is_none() {
            markdown_preview = diff.markdown_preview;
        }
        if markdown_before.is_none() {
            markdown_before = diff.markdown_before;
        }
    }
    let parse_source = if full_patch.trim().is_empty() {
        patch.as_str()
    } else {
        full_patch.as_str()
    };
    let files = if parse_source.trim().is_empty() {
        Vec::new()
    } else {
        let display_patch = strip_no_newline_markers_for_display(parse_source);
        DiffFile::parse(display_patch.as_ref())
            .map_err(|error| t!("commit.cannot_parse_diff", error = error).to_string())?
            .into_iter()
            .map(apply_extra_language_override)
            .collect()
    };
    Ok((
        FileDiff {
            path: target.path().to_path_buf(),
            rows: Arc::new(rows),
            patch: Arc::new(patch),
            full_patch: Arc::new(full_patch),
            added,
            removed,
            fingerprint: std::hash::Hasher::finish(&fingerprint),
            submodule,
            image,
            markdown_preview,
            markdown_before,
            conflict_stages: None,
        },
        files,
    ))
}

/// Ensures non-empty preview text ends with `\n` before handing it to
/// `gpui-component`'s `DiffFile`, suppressing its hardcoded "No newline at end of file"
/// footer row without changing line counts or underlying file content.
pub(crate) fn ensure_display_trailing_newline(text: &str) -> std::borrow::Cow<'_, str> {
    if text.is_empty() || text.ends_with('\n') {
        std::borrow::Cow::Borrowed(text)
    } else {
        let mut owned = String::with_capacity(text.len() + 1);
        owned.push_str(text);
        owned.push('\n');
        std::borrow::Cow::Owned(owned)
    }
}

/// Strips `\ No newline at end of file` metadata lines from the unified patch
/// string passed to `DiffFile::parse` for display, so `gpui-component` does not
/// render the "No newline at end of file" row. The raw `FileDiff.patch` and
/// `FileDiff.full_patch` remain intact for `git apply` / partial staging.
pub(crate) fn strip_no_newline_markers_for_display(patch: &str) -> std::borrow::Cow<'_, str> {
    const MARKER: &str = "\\ No newline at end of file";
    if !patch.contains(MARKER) {
        return std::borrow::Cow::Borrowed(patch);
    }
    let mut filtered = String::with_capacity(patch.len());
    for line in patch.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == MARKER {
            continue;
        }
        filtered.push_str(line);
    }
    std::borrow::Cow::Owned(filtered)
}

pub(crate) fn extra_language_for_path(path: &str) -> Option<&'static str> {
    let ext = Path::new(path).extension().and_then(|ext| ext.to_str())?;
    if ext.eq_ignore_ascii_case("vue") {
        Some("vue")
    } else if ext.eq_ignore_ascii_case("scss") || ext.eq_ignore_ascii_case("sass") {
        Some("scss")
    } else {
        None
    }
}

pub(crate) fn apply_extra_language_override(file: DiffFile) -> DiffFile {
    match extra_language_for_path(file.path().as_str()) {
        Some(language) => {
            register_extra_languages();
            file.with_language(language)
        }
        None => file,
    }
}

pub(crate) fn step_sorted_line_numbers(
    lines: &[usize],
    current: Option<usize>,
    delta: isize,
) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    let next_ix =
        match current.and_then(|line| lines.iter().position(|&candidate| candidate == line)) {
            Some(ix) => ix.saturating_add_signed(delta).min(lines.len() - 1),
            None if delta >= 0 => 0,
            None => lines.len() - 1,
        };
    Some(lines[next_ix])
}

#[derive(Clone, Copy)]
struct ParsedPatchLine {
    old_line: Option<usize>,
    new_line: Option<usize>,
}

fn parse_hunk_starts(header: &str) -> Option<(usize, usize)> {
    let rest = header.strip_prefix("@@ -")?;
    let end = rest.find(" @@")?;
    let (old_part, new_part) = rest[..end].split_once(" +")?;
    let old_start = old_part.split(',').next()?.parse::<usize>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<usize>().ok()?;
    Some((old_start, new_start))
}

fn parse_patch_lines_for_file(patch: &str, target_path: &str) -> Vec<ParsedPatchLine> {
    let mut section_matches = true;
    let mut saw_diff_header = false;
    let mut parsed = Vec::new();
    let mut old_line: Option<usize> = None;
    let mut new_line: Option<usize> = None;

    for raw_line in patch.lines() {
        if let Some(rest) = raw_line.strip_prefix("diff --git ") {
            saw_diff_header = true;
            let normalized = rest.split(" b/").nth(1).unwrap_or(rest);
            section_matches = normalized == target_path;
            old_line = None;
            new_line = None;
            continue;
        }
        if saw_diff_header && !section_matches {
            continue;
        }
        if let Some((o, n)) = parse_hunk_starts(raw_line) {
            old_line = Some(o);
            new_line = Some(n);
            continue;
        }
        let (Some(old), Some(new)) = (old_line, new_line) else {
            continue;
        };
        if let Some(first) = raw_line.as_bytes().first().copied() {
            match first {
                b' ' => {
                    parsed.push(ParsedPatchLine {
                        old_line: Some(old.max(1)),
                        new_line: Some(new.max(1)),
                    });
                    old_line = Some(old + 1);
                    new_line = Some(new + 1);
                }
                b'-' => {
                    parsed.push(ParsedPatchLine {
                        old_line: Some(old.max(1)),
                        new_line: None,
                    });
                    old_line = Some(old + 1);
                }
                b'+' => {
                    parsed.push(ParsedPatchLine {
                        old_line: None,
                        new_line: Some(new.max(1)),
                    });
                    new_line = Some(new + 1);
                }
                _ => {}
            }
        }
    }
    parsed
}

pub(crate) fn next_diff_cursor_position(
    state: &DiffState,
    current: Option<&DiffLinePosition>,
    patch: Option<&str>,
    delta: isize,
) -> Option<DiffLinePosition> {
    let files = state.files();
    if files.is_empty() {
        return None;
    }
    let file = current
        .and_then(|pos| files.iter().find(|f| f.path() == pos.path()))
        .unwrap_or(&files[0]);
    let path = file.path().clone();
    let parsed_lines = patch
        .map(|raw| parse_patch_lines_for_file(raw, path.as_str()))
        .unwrap_or_default();

    let single_column = matches!(
        file.status(),
        gpui_kit::component::diff::DiffFileStatus::Unchanged
            | gpui_kit::component::diff::DiffFileStatus::Conflicted
    );
    let ordered: Vec<DiffLinePosition> = if state.mode() == DiffMode::Split && !single_column {
        let modified_lines: Vec<DiffLinePosition> = file
            .source_lines()
            .filter(|(pos, _)| pos.side() == DiffSide::Modified)
            .map(|(pos, _)| pos)
            .collect();
        let target_side = match current.map(DiffLinePosition::side) {
            Some(side) => side,
            None if !modified_lines.is_empty() => DiffSide::Modified,
            None => DiffSide::Original,
        };
        if target_side == DiffSide::Modified {
            modified_lines
        } else if !parsed_lines.is_empty() {
            let mut seen = HashSet::new();
            parsed_lines
                .iter()
                .filter_map(|line| {
                    let old_no = line.old_line?;
                    if !seen.insert(old_no) {
                        return None;
                    }
                    let pos = DiffLinePosition::new(path.clone(), DiffSide::Original, old_no);
                    state.has_line(&pos).then_some(pos)
                })
                .collect()
        } else {
            let max_line = current
                .map(DiffLinePosition::line)
                .unwrap_or(1)
                .max(
                    modified_lines
                        .last()
                        .map(DiffLinePosition::line)
                        .unwrap_or(0),
                )
                .saturating_add(64);
            (1..=max_line)
                .filter_map(|line| {
                    let pos = DiffLinePosition::new(path.clone(), DiffSide::Original, line);
                    state.has_line(&pos).then_some(pos)
                })
                .collect()
        }
    } else {
        file.source_lines().map(|(pos, _)| pos).collect()
    };

    if ordered.is_empty() {
        return None;
    }

    let current_ix = current.filter(|pos| pos.path() == &path).and_then(|pos| {
        ordered
            .iter()
            .position(|candidate| candidate == pos)
            .or_else(|| {
                if state.mode() != DiffMode::Split && pos.side() == DiffSide::Original {
                    let mapped_new = parsed_lines.iter().find_map(|entry| {
                        (entry.old_line == Some(pos.line()))
                            .then_some(entry.new_line)
                            .flatten()
                    });
                    mapped_new.and_then(|new_no| {
                        ordered.iter().position(|candidate| {
                            candidate.side() == DiffSide::Modified && candidate.line() == new_no
                        })
                    })
                } else {
                    None
                }
            })
    });

    let next_ix = match current_ix {
        Some(ix) => ix.saturating_add_signed(delta).min(ordered.len() - 1),
        None if delta >= 0 => 0,
        None => ordered.len() - 1,
    };
    Some(ordered[next_ix].clone())
}

pub(crate) fn format_line_range_label(start: usize, end: usize) -> String {
    let lo = start.min(end).max(1);
    let hi = start.max(end).max(lo);
    if hi > lo {
        format!("L{lo}–L{hi}")
    } else {
        format!("L{lo}")
    }
}

pub(crate) fn normalize_diff_line_range(
    range: &DiffLineRange,
    files: &[DiffFile],
) -> (DiffSide, usize, usize) {
    if range.side() == range.end_side() {
        let start = range.start().min(range.end()).max(1);
        let end = range.start().max(range.end()).max(start);
        return (range.side(), start, end);
    }
    let end = range.end().max(1);
    let end_side = range.end_side();
    let (mut min_line, mut max_line) = (end, end);
    if let Some(file) = files.iter().find(|f| f.path() == range.path()) {
        let mut inside = false;
        for (pos, _) in file.source_lines() {
            let is_start = pos.side() == range.side() && pos.line() == range.start();
            let is_end = pos.side() == end_side && pos.line() == end;
            if is_start || is_end {
                inside = !inside;
                if pos.side() == end_side {
                    min_line = min_line.min(pos.line());
                    max_line = max_line.max(pos.line());
                }
                if !inside {
                    break;
                }
            } else if inside && pos.side() == end_side {
                min_line = min_line.min(pos.line());
                max_line = max_line.max(pos.line());
            }
        }
    }
    (end_side, min_line, max_line.max(min_line))
}

fn side_lines_match_path(side_lines: &ui::SideLinesCache, active_path: &str) -> bool {
    let any_entry = side_lines
        .modified
        .first()
        .or_else(|| side_lines.original.first());
    any_entry.is_some_and(|(pos, _)| pos.path().as_str() == active_path)
}

fn collect_side_lines_for_path(
    active_path: &str,
    patch: Option<&str>,
    files: &[DiffFile],
) -> ui::SideLinesCache {
    if let Some(patch_str) = patch
        && !patch_str.is_empty()
    {
        let cache = ui::SideLinesCache::from_patch(patch_str, files);
        if side_lines_match_path(&cache, active_path) {
            return cache;
        }
    }
    let mut cache = ui::SideLinesCache::default();
    if let Some(file) = files.iter().find(|f| f.path().as_str() == active_path) {
        for (pos, text) in file.source_lines() {
            let entry = (pos.clone(), text.to_string());
            match pos.side() {
                DiffSide::Original => cache.original.push(entry),
                DiffSide::Modified => cache.modified.push(entry),
            }
        }
    }
    cache
}

fn line_distance_to_hints(
    start_line: usize,
    end_line: usize,
    drag_endpoints: Option<(&DiffLinePosition, &DiffLinePosition)>,
    cursor_hint: Option<&DiffLinePosition>,
) -> usize {
    if let Some((anchor, focus)) = drag_endpoints {
        let hint_lo = anchor.line().min(focus.line());
        let hint_hi = anchor.line().max(focus.line());
        return start_line.abs_diff(hint_lo) + end_line.abs_diff(hint_hi);
    }
    if let Some(cursor) = cursor_hint {
        let c = cursor.line();
        if (start_line..=end_line).contains(&c) {
            return 0;
        }
        return c.abs_diff(start_line).min(c.abs_diff(end_line));
    }
    usize::MAX / 4
}

fn split_selected_text_lines(selected_text: &str) -> (Vec<&str>, bool) {
    let trailing_newline = selected_text.ends_with('\n');
    let without_trailing_nl = selected_text
        .strip_suffix("\r\n")
        .or_else(|| selected_text.strip_suffix('\n'))
        .unwrap_or(selected_text);
    let parts = without_trailing_nl
        .split('\n')
        .map(|part| part.strip_suffix('\r').unwrap_or(part))
        .collect();
    (parts, trailing_newline)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_code_selection_range(
    active_path: &str,
    selected_lines: Option<DiffLineRange>,
    selected_text: &str,
    drag_endpoints: Option<(&DiffLinePosition, &DiffLinePosition)>,
    original_lines: &[(DiffLinePosition, String)],
    modified_lines: &[(DiffLinePosition, String)],
    preferred_side: DiffSide,
    cursor_hint: Option<&DiffLinePosition>,
    files: &[DiffFile],
) -> Option<DiffLineRange> {
    if let Some(range) = selected_lines
        && range.path().as_str() == active_path
    {
        let (side, lo, hi) = normalize_diff_line_range(&range, files);
        return Some(DiffLineRange::new(active_path.to_string(), side, lo, hi));
    }

    if selected_text.is_empty() {
        return None;
    }

    let scoped_drag = drag_endpoints
        .filter(|(a, b)| a.path().as_str() == active_path && b.path().as_str() == active_path);
    let (parts, trailing_newline) = split_selected_text_lines(selected_text);
    if parts.is_empty() {
        return None;
    }

    let primary_side = scoped_drag.map(|(a, _)| a.side()).unwrap_or(preferred_side);
    let other_side = match primary_side {
        DiffSide::Original => DiffSide::Modified,
        DiffSide::Modified => DiffSide::Original,
    };
    let candidate_sides = [primary_side, other_side];

    let mut best_match: Option<(usize, DiffSide, usize, usize)> = None;
    for side in candidate_sides {
        let lines = match side {
            DiffSide::Original => original_lines,
            DiffSide::Modified => modified_lines,
        };
        if lines.is_empty() {
            continue;
        }
        let side_drag = scoped_drag.filter(|(a, _)| a.side() == side);
        let side_cursor =
            cursor_hint.filter(|c| c.side() == side && c.path().as_str() == active_path);

        if parts.len() == 1 {
            let needle = parts[0];
            for (pos, line_text) in lines {
                if !needle.is_empty() && !line_text.contains(needle) {
                    continue;
                }
                if needle.is_empty() && !line_text.is_empty() {
                    continue;
                }
                let dist = line_distance_to_hints(pos.line(), pos.line(), side_drag, side_cursor);
                let replace = best_match.is_none_or(|(best_dist, best_side, _, _)| {
                    (side == primary_side && best_side != primary_side) || dist < best_dist
                });
                if replace {
                    best_match = Some((dist, side, pos.line(), pos.line()));
                }
            }
        } else if lines.len() >= parts.len() {
            for start_ix in 0..=lines.len() - parts.len() {
                let first = &lines[start_ix];
                let last = &lines[start_ix + parts.len() - 1];
                if !first.1.ends_with(parts[0]) || !last.1.starts_with(parts[parts.len() - 1]) {
                    continue;
                }
                let middle_ok = (1..parts.len() - 1).all(|j| lines[start_ix + j].1 == parts[j]);
                if !middle_ok {
                    continue;
                }
                let start_line = first.0.line();
                let end_line = last.0.line();
                if end_line < start_line {
                    continue;
                }
                let dist = line_distance_to_hints(start_line, end_line, side_drag, side_cursor);
                let replace = best_match.is_none_or(|(best_dist, best_side, _, _)| {
                    (side == primary_side && best_side != primary_side) || dist < best_dist
                });
                if replace {
                    best_match = Some((dist, side, start_line, end_line));
                }
            }
        }

        if best_match.is_some() && side == primary_side {
            break;
        }
    }

    if let Some((_, side, lo, hi)) = best_match {
        return Some(DiffLineRange::new(active_path.to_string(), side, lo, hi));
    }

    if let Some((anchor, focus)) = scoped_drag {
        let side = anchor.side();
        let mut lo = anchor.line().min(focus.line()).max(1);
        let mut hi = anchor.line().max(focus.line()).max(lo);
        if trailing_newline && hi > lo && (hi - lo + 1) == parts.len() + 1 {
            if focus.line() > anchor.line() {
                hi = hi.saturating_sub(1).max(lo);
            } else if anchor.line() > focus.line() {
                lo = (lo + 1).min(hi);
            }
        }
        return Some(DiffLineRange::new(active_path.to_string(), side, lo, hi));
    }

    None
}

const VUE_INJECTIONS_QUERY: &str = r#"
; Default CSS in <style> tags
((style_element
  (raw_text) @injection.content)
 (#set! injection.language "css"))

; Default JavaScript in <script> tags
((script_element
  (raw_text) @injection.content)
 (#set! injection.language "javascript"))

; <style lang="scss"> or <style lang="sass">
((style_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#any-of? @_lang "scss" "sass")
 (#set! injection.language "scss"))

; <style lang="css"> or <style lang="postcss">
((style_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#any-of? @_lang "css" "postcss")
 (#set! injection.language "css"))

; <script lang="ts"> or <script lang="typescript">
((script_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#any-of? @_lang "ts" "typescript")
 (#set! injection.language "typescript"))

; <script lang="tsx">
((script_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#eq? @_lang "tsx")
 (#set! injection.language "tsx"))

; <script lang="js"> or <script lang="jsx">
((script_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#any-of? @_lang "js" "jsx")
 (#set! injection.language "javascript"))

; Template interpolations {{ expr }}
((interpolation
  (raw_text) @injection.content)
 (#set! injection.language "typescript"))

; Directive expressions (v-if="...", :prop="...", @click="...")
((directive_attribute
  (quoted_attribute_value
    (attribute_value) @injection.content))
 (#set! injection.language "typescript"))
"#;

/// Registers native Tree-sitter SCSS (`.scss`/`.sass`) and Vue SFC (`.vue`)
/// grammars in `LanguageRegistry`, with full `<script lang>` (`ts`/`tsx`/`js`/`jsx`),
/// `<style lang>` (`scss`/`sass`/`css`/`postcss`), and `<template>` interpolation
/// & directive expression injections.
pub(crate) fn register_extra_languages() {
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| {
        let registry = gpui_kit::component::highlighter::LanguageRegistry::singleton();

        if registry.language("scss").is_none() {
            let scss_lang = tree_sitter::Language::new(arborium_scss::language());
            let scss_config = gpui_kit::component::highlighter::LanguageConfig::new(
                "scss",
                scss_lang,
                Vec::new(),
                arborium_scss::HIGHLIGHTS_QUERY.as_str(),
                arborium_scss::INJECTIONS_QUERY,
                arborium_scss::LOCALS_QUERY,
            );
            registry.register("scss", &scss_config);
        }

        if registry.language("vue").is_none() {
            let vue_lang = tree_sitter::Language::new(arborium_vue::language());
            let vue_config = gpui_kit::component::highlighter::LanguageConfig::new(
                "vue",
                vue_lang,
                vec![
                    "typescript".into(),
                    "tsx".into(),
                    "javascript".into(),
                    "scss".into(),
                    "css".into(),
                ],
                arborium_vue::HIGHLIGHTS_QUERY.as_str(),
                VUE_INJECTIONS_QUERY,
                arborium_vue::LOCALS_QUERY,
            );
            registry.register("vue", &vue_config);
        }
    });
}

/// Highlights `text` with full Tree-sitter language injections enabled.
///
/// `gpui-component`'s default Diff highlighter calls `SyntaxHighlighter::capture_names`,
/// which intentionally disables `injections_query` before parsing, leaving Vue SFC
/// `<script lang="ts">` and `<style lang="scss">` blocks unhighlighted. Calling
/// `SyntaxHighlighter::styles` keeps injections active so embedded TypeScript,
/// JavaScript, SCSS, and CSS blocks receive full syntax highlighting.
pub(crate) fn highlight_source_with_injections(
    language: &str,
    text: &str,
    theme: &gpui_kit::component::highlighter::HighlightTheme,
) -> Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)> {
    if text.is_empty() {
        return Vec::new();
    }
    if language == "vue" || language == "scss" {
        register_extra_languages();
    }
    let mut hl = gpui_kit::component::highlighter::SyntaxHighlighter::new(language);
    let rope = gpui_kit::component::Rope::from_str(text);
    hl.update(None, &rope, None);
    hl.styles(&(0..text.len()), theme)
        .into_iter()
        .filter(|(range, style)| {
            range.start < range.end
                && range.end <= text.len()
                && text.is_char_boundary(range.start)
                && text.is_char_boundary(range.end)
                && (style.color.is_some()
                    || style.font_weight.is_some()
                    || style.font_style.is_some()
                    || style.background_color.is_some())
        })
        .collect()
}

#[cfg(test)]
mod extra_language_tests {
    use super::{
        extra_language_for_path, highlight_source_with_injections, register_extra_languages,
    };

    #[test]
    fn vue_diff_highlighter_highlights_script_ts_and_style_scss_injections() {
        let sfc = concat!(
            "<template>\n",
            "  <div v-if=\"ok\">{{ count }}</div>\n",
            "</template>\n",
            "<script setup lang=\"ts\">\n",
            "interface Item { id: string }\n",
            "const count: number = 42;\n",
            "</script>\n",
            "<style scoped lang=\"scss\">\n",
            "$primary: #ff6600;\n",
            ".box { color: $primary; }\n",
            "</style>\n",
        );
        let theme = gpui_kit::component::highlighter::HighlightTheme::default_light();
        let spans = highlight_source_with_injections("vue", sfc, &theme);

        let script_start = sfc.find("interface Item").expect("script content");
        let script_end = sfc.find("</script>").expect("script close");
        let style_start = sfc.find("$primary:").expect("style content");
        let style_end = sfc.find("</style>").expect("style close");

        let script_colored = spans
            .iter()
            .filter(|(r, s)| r.start >= script_start && r.end <= script_end && s.color.is_some())
            .count();
        let style_colored = spans
            .iter()
            .filter(|(r, s)| r.start >= style_start && r.end <= style_end && s.color.is_some())
            .count();

        assert!(
            script_colored >= 3,
            "expected TypeScript highlights inside <script setup lang=\"ts\">, got {script_colored}"
        );
        assert!(
            style_colored >= 2,
            "expected SCSS highlights inside <style scoped lang=\"scss\">, got {style_colored}"
        );
    }

    #[test]
    fn registers_vue_and_scss_grammars_with_valid_queries() {
        register_extra_languages();
        let registry = gpui_kit::component::highlighter::LanguageRegistry::singleton();

        let scss = registry.language("scss").expect("scss registered");
        let scss_lang = scss.language.expect("scss grammar");
        tree_sitter::Query::new(&scss_lang, scss.highlights.as_ref())
            .expect("scss highlights query compiles");

        let vue = registry.language("vue").expect("vue registered");
        let vue_lang = vue.language.expect("vue grammar");
        tree_sitter::Query::new(&vue_lang, vue.highlights.as_ref())
            .expect("vue highlights query compiles");
        tree_sitter::Query::new(&vue_lang, vue.injections.as_ref())
            .expect("vue injections query compiles");

        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&vue_lang).expect("set vue language");
        let sfc = "<template><div v-if=\"ok\">{{ count }}</div></template>\n<script lang=\"ts\">const count: number = 1;</script>\n<style lang=\"scss\">$primary: #fff; .box { color: $primary; }</style>";
        let tree = parser.parse(sfc, None).expect("parse vue sfc");
        assert!(!tree.root_node().has_error());
    }

    #[test]
    fn maps_vue_and_scss_paths_while_leaving_less_unchanged() {
        assert_eq!(extra_language_for_path("src/App.vue"), Some("vue"));
        assert_eq!(extra_language_for_path("src/theme.scss"), Some("scss"));
        assert_eq!(extra_language_for_path("src/theme.sass"), Some("scss"));
        assert_eq!(extra_language_for_path("src/theme.less"), None);
    }

    #[test]
    fn display_helpers_suppress_no_newline_marker_without_altering_line_counts() {
        use super::{ensure_display_trailing_newline, strip_no_newline_markers_for_display};
        use gpui_kit::component::diff::DiffFile;

        assert_eq!(ensure_display_trailing_newline("").as_ref(), "");
        assert_eq!(ensure_display_trailing_newline("a\n").as_ref(), "a\n");
        let normalized = ensure_display_trailing_newline("line1\nline2");
        assert_eq!(normalized.as_ref(), "line1\nline2\n");
        let preview = DiffFile::unchanged("Jenkinsfile", normalized.as_ref());
        assert_eq!(preview.path().as_str(), "Jenkinsfile");
        assert!(!preview.has_changes());

        let patch = concat!(
            "diff --git a/Jenkinsfile b/Jenkinsfile\n",
            "--- a/Jenkinsfile\n",
            "+++ b/Jenkinsfile\n",
            "@@ -1,2 +1,2 @@\n",
            " line1\n",
            "-old\n",
            "\\ No newline at end of file\n",
            "+new\n",
            "\\ No newline at end of file\n",
        );
        let display_patch = strip_no_newline_markers_for_display(patch);
        assert!(!display_patch.contains("\\ No newline at end of file"));
        assert_eq!(display_patch.lines().count(), 7);
        let files = DiffFile::parse(display_patch.as_ref()).expect("parse stripped patch");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].additions(), 1);
        assert_eq!(files[0].deletions(), 1);
    }
}
