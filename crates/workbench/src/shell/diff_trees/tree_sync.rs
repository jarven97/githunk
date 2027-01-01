use super::*;

impl AppShell {
    pub fn refresh_changed_files_all_expanded(&mut self, cx: &App) {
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
            ui::all_file_items_expanded(changes, &self.file_tree_diff.expanded_tree_items)
        };
        if self.file_tree_diff.changed_files_index.all_expanded != all_expanded {
            let mut updated = (*self.file_tree_diff.changed_files_index).clone();
            updated.all_expanded = all_expanded;
            self.file_tree_diff.changed_files_index = Arc::new(updated);
        }
    }

    pub fn refresh_commit_files_all_expanded(&mut self, cx: &App) {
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
            ui::commit_items_all_expanded(files, &self.file_tree_diff.expanded_tree_items);
    }

    pub fn sync_file_tree(&mut self, cx: &mut Context<Self>) {
        let Some((id, generation, worktree, changes, selected, selected_staged, in_conflict)) =
            self.active_tab().map(|tab| {
                let tab = tab.read(cx);
                let staged = tab.selected_change_is_staged();
                let changes = tab.changes();
                let in_conflict = tab.merge_head().is_some()
                    || tab.cherry_pick_head().is_some()
                    || tab.revert_head().is_some()
                    || tab.snapshot.as_ref().is_some_and(|s| s.rebase_in_progress)
                    || changes.iter().any(|c| c.is_conflict());
                let selected = tab.selected_path().map(|path| {
                    let is_folder = !changes.iter().any(|change| change.path == path);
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
                    changes,
                    selected,
                    staged,
                    in_conflict,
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
            in_conflict,
        );
        const ASYNC_FILE_TREE_THRESHOLD: usize = 500;
        let changed = self.file_tree_diff.file_tree_revision.as_ref() != Some(&revision);
        if changed
            && !cfg!(any(test, feature = "test-support"))
            && changes.len() > ASYNC_FILE_TREE_THRESHOLD
        {
            self.file_tree_diff.file_tree_revision = Some(revision.clone());
            self.file_tree_diff.file_tree_last_revealed = Some(selection_key.clone());
            let changes_owned = changes.to_vec();
            let expanded = self.file_tree_diff.expanded_tree_items.clone();
            let view = self.file_tree_diff.file_tree_view;
            let app = cx.weak_entity();
            cx.spawn(async move |_, cx| {
                let (index, unstaged_nodes, staged_nodes) =
                    run_on_compute_pool(cx.background_executor(), move || {
                        let index = Arc::new(ui::ChangedFilesIndex::build_in_mode(
                            &changes_owned,
                            &expanded,
                            view,
                            in_conflict,
                        ));
                        let unstaged = ui::prepare_section_change_nodes_in_mode(
                            &changes_owned,
                            &expanded,
                            view,
                            ui::ChangeSection::Unstaged,
                            in_conflict,
                        );
                        let staged = ui::prepare_section_change_nodes_in_mode(
                            &changes_owned,
                            &expanded,
                            view,
                            ui::ChangeSection::Staged,
                            in_conflict,
                        );
                        (index, unstaged, staged)
                    })
                    .await;
                let _ = app.update(cx, |app, cx| {
                    if app.file_tree_diff.file_tree_revision.as_ref() != Some(&revision) {
                        return;
                    }
                    let unstaged = ui::prepared_nodes_to_tree_items(unstaged_nodes);
                    let staged = ui::prepared_nodes_to_tree_items(staged_nodes);
                    app.file_tree_diff.changed_files_index = index;
                    app.file_tree_diff
                        .unstaged_file_tree
                        .update(cx, |tree, cx| {
                            set_tree_items_preserving_scroll(tree, unstaged, cx);
                            if !selected_staged && let Some(id) = selected.as_ref() {
                                if selection_changed {
                                    tree.reveal_item(id, ScrollStrategy::Nearest, cx);
                                }
                                let idx = tree.index_of(id);
                                tree.set_selected_index(idx, cx);
                            } else {
                                tree.set_selected_index(None, cx);
                            }
                        });
                    app.file_tree_diff.staged_file_tree.update(cx, |tree, cx| {
                        set_tree_items_preserving_scroll(tree, staged, cx);
                        if selected_staged && let Some(id) = selected.as_ref() {
                            if selection_changed {
                                tree.reveal_item(id, ScrollStrategy::Nearest, cx);
                            }
                            let idx = tree.index_of(id);
                            tree.set_selected_index(idx, cx);
                        } else {
                            tree.set_selected_index(None, cx);
                        }
                    });
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let (unstaged_items, staged_items, new_index) = if changed {
            let index = Arc::new(ui::ChangedFilesIndex::build_in_mode(
                changes,
                &self.file_tree_diff.expanded_tree_items,
                self.file_tree_diff.file_tree_view,
                in_conflict,
            ));
            let unstaged = ui::build_section_change_items_in_mode(
                changes,
                &self.file_tree_diff.expanded_tree_items,
                self.file_tree_diff.file_tree_view,
                ui::ChangeSection::Unstaged,
                in_conflict,
            );
            let staged = ui::build_section_change_items_in_mode(
                changes,
                &self.file_tree_diff.expanded_tree_items,
                self.file_tree_diff.file_tree_view,
                ui::ChangeSection::Staged,
                in_conflict,
            );
            (Some(unstaged), Some(staged), Some(index))
        } else {
            (None, None, None)
        };
        if let Some(index) = new_index {
            self.file_tree_diff.changed_files_index = index;
        }
        if changed || selection_changed {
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
        }
        self.file_tree_diff.file_tree_revision = Some(revision);
        self.file_tree_diff.file_tree_last_revealed = Some(selection_key);
    }

    pub fn set_file_tree_view(&mut self, view: ui::FileTreeView, cx: &mut Context<Self>) {
        if self.file_tree_diff.file_tree_view == view {
            return;
        }

        self.file_tree_diff.file_tree_view = view;
        self.sync_file_tree(cx);
        self.reorder_active_multi_file_diff(cx);
        cx.notify();
    }

    pub fn save_file_tree_expanded_items(&mut self) {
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

    pub fn schedule_save_file_tree_expanded_items(&mut self, cx: &mut Context<Self>) {
        self.file_tree_diff.tree_expansion_save_gen =
            self.file_tree_diff.tree_expansion_save_gen.wrapping_add(1);
        if cfg!(any(test, feature = "test-support")) {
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

    pub fn set_all_file_items_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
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

    pub fn set_commit_file_tree_view(&mut self, view: ui::FileTreeView, cx: &mut Context<Self>) {
        if self.file_tree_diff.commit_file_tree_view == view {
            return;
        }

        self.file_tree_diff.commit_file_tree_view = view;
        self.sync_commit_file_tree(cx);
        self.reorder_active_multi_file_diff(cx);
        cx.notify();
    }

    pub fn set_all_commit_file_items_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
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

    pub fn sync_commit_file_tree(&mut self, cx: &mut Context<Self>) {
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
            self.file_tree_diff.commit_files_statuses_revision = self
                .file_tree_diff
                .commit_files_statuses_revision
                .wrapping_add(1);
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
        const ASYNC_COMMIT_TREE_THRESHOLD: usize = 500;
        let changed = self.file_tree_diff.commit_file_tree_revision.as_ref() != Some(&revision);
        if changed
            && !cfg!(any(test, feature = "test-support"))
            && files_len > ASYNC_COMMIT_TREE_THRESHOLD
            && let Some(tab) = self.active_tab()
        {
            let files_owned = {
                let tab = tab.read(cx);
                match target {
                    Some(target) => tab.comparison_files(target).unwrap_or_default().to_vec(),
                    None => oid
                        .and_then(|oid| tab.commit_files(oid))
                        .unwrap_or_default()
                        .to_vec(),
                }
            };
            self.file_tree_diff.commit_file_tree_revision = Some(revision);
            self.file_tree_diff.commit_file_tree_last_revealed = Some(selection_key);
            let expanded = self.file_tree_diff.expanded_tree_items.clone();
            let view = self.file_tree_diff.commit_file_tree_view;
            let app = cx.weak_entity();
            cx.spawn(async move |_, cx| {
                let (statuses, all_expanded, built_nodes) =
                    run_on_compute_pool(cx.background_executor(), move || {
                        let statuses: HashMap<PathBuf, githunk_core::ChangeKind> = files_owned
                            .iter()
                            .map(|file| {
                                (
                                    file.path.clone(),
                                    file.staged
                                        .or(file.unstaged)
                                        .unwrap_or(githunk_core::ChangeKind::Modified),
                                )
                            })
                            .collect();
                        let all_expanded = ui::commit_items_all_expanded(&files_owned, &expanded);
                        let built = ui::prepare_commit_nodes(&files_owned, &expanded, view);
                        (Arc::new(statuses), all_expanded, built)
                    })
                    .await;
                let _ = app.update(cx, |app, cx| {
                    if app.file_tree_diff.commit_file_tree_revision.as_ref() != Some(&revision) {
                        return;
                    }
                    let built = ui::prepared_nodes_to_tree_items(built_nodes);
                    app.file_tree_diff.commit_files_statuses = statuses;
                    app.file_tree_diff.commit_files_statuses_revision = app
                        .file_tree_diff
                        .commit_files_statuses_revision
                        .wrapping_add(1);
                    app.file_tree_diff.commit_files_all_expanded = all_expanded;
                    let tree_entity = if target.is_some() {
                        app.file_tree_diff.comparison_file_tree.clone()
                    } else {
                        app.file_tree_diff.commit_file_tree.clone()
                    };
                    tree_entity.update(cx, |tree, cx| {
                        set_tree_items_preserving_scroll(tree, built, cx);
                        if let Some(id) = selected.as_ref() {
                            if selection_changed {
                                tree.reveal_item(id, ScrollStrategy::Nearest, cx);
                            }
                            let idx = tree.index_of(id);
                            tree.set_selected_index(idx, cx);
                        } else {
                            tree.set_selected_index(None, cx);
                        }
                    });
                    cx.notify();
                });
            })
            .detach();
            return;
        }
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
                    let statuses: HashMap<PathBuf, githunk_core::ChangeKind> = files
                        .iter()
                        .map(|file| {
                            (
                                file.path.clone(),
                                file.staged
                                    .or(file.unstaged)
                                    .unwrap_or(githunk_core::ChangeKind::Modified),
                            )
                        })
                        .collect();
                    let all_expanded = ui::commit_items_all_expanded(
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
            self.file_tree_diff.commit_files_statuses_revision = self
                .file_tree_diff
                .commit_files_statuses_revision
                .wrapping_add(1);
        }
        if let Some(all_expanded) = new_all_expanded {
            self.file_tree_diff.commit_files_all_expanded = all_expanded;
        }
        if changed || selection_changed {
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
        }
        self.file_tree_diff.commit_file_tree_revision = Some(revision);
        self.file_tree_diff.commit_file_tree_last_revealed = Some(selection_key);
    }

    pub fn select_path(&mut self, path: PathBuf, staged: bool, cx: &mut Context<Self>) {
        self.select_path_inner(path, staged, false, cx);
    }

    pub fn select_path_preserving_diff(
        &mut self,
        path: PathBuf,
        staged: bool,
        cx: &mut Context<Self>,
    ) {
        self.select_path_inner(path, staged, true, cx);
    }

    pub(crate) fn select_path_inner(
        &mut self,
        path: PathBuf,
        staged: bool,
        preserve_diff: bool,
        cx: &mut Context<Self>,
    ) {
        self.reset_blame_view();
        self.reset_code_pointer_state();
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::DiffViewCleared, cx);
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
            let scroll_target = tab.read(cx).selected_path().map(Path::to_path_buf);
            if !scroll_target
                .as_deref()
                .is_some_and(|p| self.try_scroll_multi_file_to_path(p, cx))
            {
                if self.file_tree_diff.diff_multi_file && self.active_multi_file_toggle_info(cx).0 {
                    self.load_active_multi_file_diff(cx);
                } else {
                    self.load_diff(tab, cx);
                }
            }
        }
        cx.notify();
    }

    pub fn diff_state(
        &mut self,
        tab: &Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) -> Entity<DiffState> {
        match tab.read(cx).active_diff_target() {
            Some(target) => self.diff_state_for_target(tab, &target, cx),
            None => self.file_tree_diff.empty_diff_state.clone(),
        }
    }

    pub(crate) fn subscribe_diff_state(&self, state: &Entity<DiffState>, cx: &mut Context<Self>) {
        cx.subscribe(state, |app, state, event: &DiffEvent, cx| {
            app.handle_diff_event(&state, event, cx);
        })
        .detach();
    }

    pub fn diff_state_for_target(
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

    pub fn comparison_diff_state(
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

    pub(crate) fn apply_diff_state_preferences(
        &self,
        state: &Entity<DiffState>,
        files: Option<Vec<DiffFile>>,
        overview_patch: &str,
        cx: &mut App,
    ) {
        self.apply_diff_state_preferences_inner(state, files, overview_patch, false, cx);
    }

    pub(crate) fn apply_diff_state_preferences_preserving_scroll(
        &self,
        state: &Entity<DiffState>,
        files: Option<Vec<DiffFile>>,
        overview_patch: &str,
        cx: &mut App,
    ) {
        self.apply_diff_state_preferences_inner(state, files, overview_patch, true, cx);
    }

    fn apply_diff_state_preferences_inner(
        &self,
        state: &Entity<DiffState>,
        files: Option<Vec<DiffFile>>,
        overview_patch: &str,
        preserve_scroll: bool,
        cx: &mut App,
    ) {
        let mode = self.file_tree_diff.diff_mode;
        let full_context = self.file_tree_diff.diff_full_context;
        let inline_unit = self.file_tree_diff.diff_inline_mode.to_inline_unit();
        state.update(cx, |state, cx| {
            if let Some(files) = files {
                let unchanged_two_sided = is_unchanged_two_sided_diff(&files);
                let expand_all = full_context || unchanged_two_sided;
                let ctx_lines = if expand_all { None } else { Some(3) };
                if preserve_scroll {
                    state.replace_files_preserving_scroll_with_options(
                        files,
                        mode,
                        inline_unit,
                        ctx_lines,
                        expand_all,
                        cx,
                    );
                } else {
                    state.replace_files_with_options(
                        files,
                        mode,
                        inline_unit,
                        ctx_lines,
                        expand_all,
                        cx,
                    );
                    if expand_all && !unchanged_two_sided {
                        scroll_diff_to_first_change(state, overview_patch, cx);
                    }
                }
                state.clear_syntax_highlighter(cx);
            } else {
                if state.mode() != mode {
                    state.set_mode(mode, cx);
                }
                state.set_inline_unit(inline_unit, cx);
                let expand_all = full_context || is_unchanged_two_sided_diff(state.files());
                if expand_all {
                    state.set_context_lines(None, cx);
                    state.expand_unchanged(cx);
                } else {
                    state.set_context_lines(Some(3), cx);
                    state.collapse_unchanged(cx);
                }
            }
        });
    }

    pub fn set_diff_mode(
        &mut self,
        state: &Entity<DiffState>,
        mode: DiffMode,
        cx: &mut Context<Self>,
    ) {
        if self.file_tree_diff.diff_mode == mode {
            return;
        }
        self.file_tree_diff.diff_mode = mode;
        // Only re-project the active DiffState now; cached DiffStates lazily
        // sync mode/context/inline_unit when next displayed via
        // `apply_diff_state_preferences`.
        state.update(cx, |state, cx| state.set_mode(mode, cx));
        self.settings_form.settings.diff_mode = mode;
        self.save_settings();
        cx.notify();
    }

    pub fn set_conflict_view_mode(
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
