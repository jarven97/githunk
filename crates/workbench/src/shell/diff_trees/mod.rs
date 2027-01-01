mod tree_sync;

use super::*;

mod blame_and_history;
mod code_cursor;
mod code_search;
mod conflict_and_preview;
mod file_preview;
mod helpers;
mod inline_blame;
mod media_input;
mod multi_file;
mod repo_ops;

pub use helpers::*;
pub use media_input::*;
pub use multi_file::MultiFileDiffScope;

/// Replaces a `TreeState`'s items while preserving its vertical/horizontal
/// scroll offset so expanding, collapsing, or refreshing folders never yanks
/// the viewport back to the top.
pub(crate) fn set_tree_items_preserving_scroll(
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

impl AppShell {
    pub fn load_active_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        if self.file_tree_diff.diff_multi_file
            && self.active_tab().is_some_and(|active| active == tab)
            && self.active_multi_file_toggle_info(cx).0
        {
            self.load_active_multi_file_diff(cx);
            return;
        }
        match tab.read(cx).active_diff_target() {
            Some(ActiveDiff::WorkingTree { .. }) => self.load_diff(tab, cx),
            Some(ActiveDiff::Commit { .. }) => self.load_commit_diff(tab, cx),
            Some(ActiveDiff::Comparison { comparison, .. }) => {
                self.load_comparison_files(tab.clone(), comparison, cx);
                self.load_comparison_diff(tab, cx);
            }
            None => {}
        }
    }

    /// Refreshes the active diff ONLY when it targets mutable working-tree
    /// content (`ActiveDiff::WorkingTree` or `Comparison::WorkingTree`).
    /// Immutable commit diffs and commit-to-commit comparisons are never
    /// reloaded on background refreshes, and unchanged worktree diffs are
    /// skipped in-place without resetting scroll position.
    pub fn refresh_active_worktree_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let is_mutable = {
            let tab_ref = tab.read(cx);
            matches!(
                tab_ref.active_diff_target(),
                Some(
                    ActiveDiff::WorkingTree { .. }
                        | ActiveDiff::Comparison {
                            comparison: Comparison::WorkingTree { .. },
                            ..
                        }
                )
            )
        };
        if !is_mutable {
            return;
        }
        if self.file_tree_diff.diff_multi_file
            && self.active_tab().is_some_and(|active| active == tab)
            && self.active_multi_file_toggle_info(cx).0
        {
            if let Some(ActiveDiff::Comparison {
                comparison: comparison @ Comparison::WorkingTree { .. },
                ..
            }) = tab.read(cx).active_diff_target()
            {
                self.refresh_comparison_files(tab, comparison, cx);
                return;
            }
            self.refresh_active_worktree_multi_file_diff(cx);
            return;
        }
        match tab.read(cx).active_diff_target() {
            Some(ActiveDiff::WorkingTree { .. }) => self.load_diff_with_options(tab, true, cx),
            Some(ActiveDiff::Comparison {
                comparison: comparison @ Comparison::WorkingTree { .. },
                ..
            }) => {
                self.refresh_comparison_files(tab, comparison, cx);
            }
            _ => {}
        }
    }

    pub fn load_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        self.load_diff_with_options(tab, false, cx);
    }

    fn load_diff_with_options(
        &mut self,
        tab: Entity<RepoTab>,
        preserve_scroll: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, target, changes, staged, generation, worktree, diff_generation)) =
            tab.update(cx, |tab, _| {
                let target = match tab.active_diff_target()? {
                    ActiveDiff::WorkingTree { path } => ActiveDiff::WorkingTree { path },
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
            ActiveDiff::WorkingTree { path } => format!("worktree:{}", path.display()),
            ActiveDiff::Commit { oid, path } => {
                format!(
                    "commit:{} path={}",
                    githunk_core::oid_hex(oid),
                    path.display()
                )
            }
            ActiveDiff::Comparison { .. } => "comparison".to_string(),
        };
        let cancel = self.tab_cancel_token(id);
        let inline_unit = self.file_tree_diff.diff_inline_mode.to_inline_unit();
        let slot = self.git_slots.active_diff.clone();
        let slot_gen = slot.next();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = if cancel.is_cancelled() {
                None
            } else {
                let result = load_worktree_changes_diff(
                    Rc::clone(&bundle.read),
                    cx.background_executor(),
                    &context,
                    &target,
                    &changes,
                    staged,
                )
                .await;
                if cancel.is_cancelled() || !slot.is_current(slot_gen) {
                    None
                } else {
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
                    if cancel.is_cancelled() || !slot.is_current(slot_gen) {
                        None
                    } else {
                        Some(result)
                    }
                }
            };
            let Some(result) = result else {
                let _ = app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, _| tab.finish_diff_load(&target, diff_generation));
                    }
                });
                return;
            };
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                if cancel.is_cancelled() {
                    current.update(cx, |tab, _| tab.finish_diff_load(&target, diff_generation));
                    return;
                }
                app.finish_diff_load_timed_with_options(
                    current,
                    target,
                    generation,
                    worktree,
                    diff_generation,
                    result,
                    Some((diff_kind, started)),
                    preserve_scroll,
                    cx,
                );
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finish_diff_load_timed(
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
        self.finish_diff_load_timed_with_options(
            current,
            target,
            generation,
            worktree,
            diff_generation,
            result,
            timing,
            false,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_diff_load_timed_with_options(
        &mut self,
        current: Entity<RepoTab>,
        target: ActiveDiff,
        generation: u64,
        worktree: PathBuf,
        diff_generation: u64,
        result: Result<(FileDiff, Vec<DiffFile>), String>,
        timing: Option<(String, Instant)>,
        preserve_scroll: bool,
        cx: &mut Context<Self>,
    ) {
        let (has_snapshot, generation_matches, worktree_matches, target_matches, has_loaded_diff) = {
            let tab_ref = current.read(cx);
            (
                tab_ref.snapshot.is_some(),
                tab_ref.generation == generation,
                tab_ref.active_worktree == worktree,
                tab_ref.accepts_diff_result(target.clone(), diff_generation),
                tab_ref.diff_for(&target).is_some(),
            )
        };
        let accepted = has_snapshot && generation_matches && worktree_matches && target_matches;
        current.update(cx, |tab, _| tab.finish_diff_load(&target, diff_generation));
        if !accepted {
            if has_snapshot
                && !generation_matches
                && worktree_matches
                && target_matches
                && !has_loaded_diff
            {
                self.load_active_diff(current, cx);
            }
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
                let existing_files = state.read(cx).files().to_vec();
                let existing_tab_diff = current.read(cx).diff_for(&target).is_some();
                let same_content = current
                    .read(cx)
                    .diff_for(&target)
                    .is_some_and(|existing| existing.is_equivalent_to(&diff))
                    || (!existing_files.is_empty()
                        && existing_files.len() == files.len()
                        && existing_files
                            .iter()
                            .zip(&files)
                            .all(|(a, b)| a.has_same_diff_content(b)));
                let unchanged_diff = existing_tab_diff && same_content;
                if !unchanged_diff {
                    let overview_patch = if !diff.full_patch.is_empty() {
                        diff.full_patch.as_str()
                    } else {
                        diff.patch.as_str()
                    };
                    let keep_scroll = preserve_scroll && !existing_files.is_empty();
                    if keep_scroll {
                        self.apply_diff_state_preferences_preserving_scroll(
                            &state,
                            Some(files),
                            overview_patch,
                            cx,
                        );
                    } else {
                        self.apply_diff_state_preferences(&state, Some(files), overview_patch, cx);
                    }
                    current.update(cx, |tab, cx| {
                        tab.apply_diff(target, diff);
                        cx.notify();
                    });
                }
                if let Some(anchor) = self
                    .file_tree_diff
                    .pending_single_file_viewport_anchor
                    .take()
                {
                    state.update(cx, |s, cx| {
                        let _ = s.restore_viewport_anchor(&anchor, cx);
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

    pub fn select_comparison_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.reset_blame_view();
        self.reset_code_pointer_state();
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::DiffViewCleared, cx);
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
        let scroll_path = tab
            .read(cx)
            .comparison_selected_path()
            .map(Path::to_path_buf);
        if !scroll_path
            .as_deref()
            .is_some_and(|p| self.try_scroll_multi_file_to_path(p, cx))
        {
            if self.file_tree_diff.diff_multi_file && self.active_multi_file_toggle_info(cx).0 {
                self.load_active_multi_file_diff(cx);
            } else {
                self.load_comparison_diff(tab, cx);
            }
        }
        cx.notify();
    }

    pub fn load_comparison_files(
        &mut self,
        tab: Entity<RepoTab>,
        target: Comparison,
        cx: &mut Context<Self>,
    ) {
        self.load_comparison_files_with_options(tab, target, false, cx);
    }

    pub fn refresh_comparison_files(
        &mut self,
        tab: Entity<RepoTab>,
        target: Comparison,
        cx: &mut Context<Self>,
    ) {
        self.load_comparison_files_with_options(tab, target, true, cx);
    }

    fn load_comparison_files_with_options(
        &mut self,
        tab: Entity<RepoTab>,
        target: Comparison,
        force_refresh: bool,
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
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, generation, worktree)) = tab.update(cx, |tab, _| {
            let context = tab.snapshot.as_ref()?.context.clone();
            let started = if force_refresh {
                tab.begin_comparison_files_refresh(target)
            } else {
                tab.begin_comparison_files_load(target)
            };
            if !started {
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
        let slot = self.git_slots.comparison_files.clone();
        let slot_gen = slot.next();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = match target {
                Comparison::Commits(pair) => {
                    bundle.read.load_commit_pair_files(context, pair).await
                }
                Comparison::WorkingTree { oid } => {
                    bundle.read.commit_worktree_files(context, oid).await
                }
            };
            if !slot.is_current(slot_gen) {
                let _ = app.update(cx, |app, cx| {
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
            }
            let _ = app.update(cx, |app, cx| {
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

    pub fn finish_comparison_files_load(
        &mut self,
        current: Entity<RepoTab>,
        worktree: PathBuf,
        target: Comparison,
        generation: u64,
        result: Result<Vec<githunk_core::FileChange>, githunk_backend::BackendError>,
        cx: &mut Context<Self>,
    ) {
        let worktree_refresh = matches!(target, Comparison::WorkingTree { .. }) && result.is_ok();
        let tab_id = current.read(cx).id;
        let files_changed = match &result {
            Ok(files) => current.read(cx).comparison_files(target) != Some(files.as_slice()),
            Err(_) => true,
        };
        let accepted = current.update(cx, |tab, cx| {
            tab.finish_comparison_files_load(&worktree, target);
            let accepted = tab.generation == generation && tab.active_worktree == worktree;
            if accepted {
                match result {
                    Ok(files) => tab.apply_comparison_files(target, files),
                    Err(error) => tab.error = Some(error.to_string()),
                }
                if files_changed || !worktree_refresh {
                    cx.notify();
                }
            }
            accepted
        });
        if accepted && worktree_refresh {
            if files_changed {
                self.file_tree_diff.commit_file_tree_revision = None;
            }
            // Invalidate cached diff payloads so worktree edits reload, while
            // keeping existing DiffState entities alive so unchanged diffs
            // retain their scroll position.
            retain_cached(&mut self.file_tree_diff.comparison_diffs, |key| {
                key.0 != tab_id || key.1 != worktree || key.3 != target
            });
        }
        self.sync_commit_file_tree(cx);
        if current.read(cx).comparison_target() == Some(target) {
            if !accepted {
                self.load_comparison_files(current.clone(), target, cx);
            }
            if accepted
                && self.detached_diff_host.is_some()
                && current.read(cx).comparison_selected_path().is_none()
            {
                self.detached_auto_select_comparison_file(current.clone(), target, cx);
                return;
            }
            if self.file_tree_diff.diff_multi_file && self.active_multi_file_toggle_info(cx).0 {
                if worktree_refresh {
                    self.refresh_active_worktree_multi_file_diff(cx);
                } else {
                    self.load_active_multi_file_diff_without_scroll(cx);
                }
            } else {
                self.load_comparison_diff_with_options(current, worktree_refresh, cx);
            }
        }
    }

    pub fn load_comparison_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        self.load_comparison_diff_with_options(tab, false, cx);
    }

    fn load_comparison_diff_with_options(
        &mut self,
        tab: Entity<RepoTab>,
        preserve_scroll: bool,
        cx: &mut Context<Self>,
    ) {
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
            let _ = preserve_scroll;
            self.apply_diff_state_preferences(&state, None, &overview_patch, cx);
            if let Some(anchor) = self
                .file_tree_diff
                .pending_single_file_viewport_anchor
                .take()
            {
                state.update(cx, |s, cx| {
                    let _ = s.restore_viewport_anchor(&anchor, cx);
                });
            }
            cx.notify();
            return;
        }
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some(diff_generation) =
            tab.update(cx, |tab, _| tab.begin_comparison_diff_load(target, &path))
        else {
            return;
        };
        let started = Instant::now();
        let diff_kind = format!("comparison path={}", path.display());
        let cancel = self.tab_cancel_token(id);
        let inline_unit = self.file_tree_diff.diff_inline_mode.to_inline_unit();
        let slot = self.git_slots.comparison_diff.clone();
        let slot_gen = slot.next();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = if cancel.is_cancelled() {
                None
            } else {
                let result = load_comparison_changes_diff(
                    Rc::clone(&bundle.read),
                    cx.background_executor(),
                    &context,
                    target,
                    &path,
                    &changes,
                )
                .await;
                if cancel.is_cancelled() || !slot.is_current(slot_gen) {
                    None
                } else {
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
                    if cancel.is_cancelled() || !slot.is_current(slot_gen) {
                        None
                    } else {
                        Some(result)
                    }
                }
            };
            let Some(result) = result else {
                let _ = app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, _| {
                            tab.finish_comparison_diff_load(target, &path, diff_generation);
                        });
                    }
                });
                return;
            };
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let (
                    has_snapshot,
                    generation_matches,
                    worktree_matches,
                    target_matches,
                    has_loaded_diff,
                ) = {
                    let tab_ref = current.read(cx);
                    (
                        tab_ref.snapshot.is_some(),
                        tab_ref.generation == generation,
                        tab_ref.active_worktree == worktree,
                        tab_ref.accepts_comparison_diff_result(target, &path, diff_generation),
                        tab_ref.comparison_diff().is_some(),
                    )
                };
                let accepted = !cancel.is_cancelled()
                    && has_snapshot
                    && generation_matches
                    && worktree_matches
                    && target_matches;
                current.update(cx, |tab, _| {
                    tab.finish_comparison_diff_load(target, &path, diff_generation);
                });
                if !accepted {
                    if !cancel.is_cancelled()
                        && has_snapshot
                        && !generation_matches
                        && worktree_matches
                        && target_matches
                        && !has_loaded_diff
                    {
                        app.load_comparison_diff_with_options(current, preserve_scroll, cx);
                    }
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
                        let existing_files = state.read(cx).files().to_vec();
                        let existing_tab_diff = current.read(cx).comparison_diff().is_some();
                        let same_content = current
                            .read(cx)
                            .comparison_diff()
                            .is_some_and(|existing| existing.is_equivalent_to(&diff))
                            || (!existing_files.is_empty()
                                && existing_files.len() == files.len()
                                && existing_files
                                    .iter()
                                    .zip(&files)
                                    .all(|(a, b)| a.has_same_diff_content(b)));
                        let unchanged_diff = existing_tab_diff && same_content;
                        if !unchanged_diff {
                            let overview_patch = if !diff.full_patch.is_empty() {
                                diff.full_patch.as_str()
                            } else {
                                diff.patch.as_str()
                            };
                            if preserve_scroll && !existing_files.is_empty() {
                                app.apply_diff_state_preferences_preserving_scroll(
                                    &state,
                                    Some(files),
                                    overview_patch,
                                    cx,
                                );
                            } else {
                                app.apply_diff_state_preferences(
                                    &state,
                                    Some(files),
                                    overview_patch,
                                    cx,
                                );
                            }
                        }
                        app.file_tree_diff
                            .comparison_diffs
                            .put(diff_key, diff.clone());
                        if !unchanged_diff {
                            current.update(cx, |tab, cx| {
                                tab.apply_comparison_diff(target, diff);
                                cx.notify();
                            });
                        }
                        if let Some(anchor) = app
                            .file_tree_diff
                            .pending_single_file_viewport_anchor
                            .take()
                        {
                            state.update(cx, |s, cx| {
                                let _ = s.restore_viewport_anchor(&anchor, cx);
                            });
                        }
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

    pub fn select_commit_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.reset_blame_view();
        self.reset_code_pointer_state();
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::DiffViewCleared, cx);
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
        self.sync_commit_file_tree(cx);
        let path_for_scroll = tab.read(cx).selected_commit_path().map(Path::to_path_buf);
        if !path_for_scroll
            .as_deref()
            .is_some_and(|p| self.try_scroll_multi_file_to_path(p, cx))
        {
            if self.file_tree_diff.diff_multi_file && self.active_multi_file_toggle_info(cx).0 {
                self.load_active_multi_file_diff(cx);
            } else {
                self.load_commit_diff(tab, cx);
            }
        }
        cx.notify();
    }

    pub fn load_commit_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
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
                let mut changes = tab.commit_changes(commit_oid, path);
                if changes.is_empty() {
                    changes.push(FileChange {
                        path: path.clone(),
                        old_path: None,
                        staged: None,
                        unstaged: Some(githunk_core::ChangeKind::Modified),
                    });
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
            githunk_core::oid_hex(&oid),
            target.path().display()
        );
        let cancel = self.tab_cancel_token(id);
        let inline_unit = self.file_tree_diff.diff_inline_mode.to_inline_unit();
        let slot = self.git_slots.active_diff.clone();
        let slot_gen = slot.next();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = if cancel.is_cancelled() {
                None
            } else {
                let result = load_commit_changes_diff(
                    Rc::clone(&bundle.read),
                    cx.background_executor(),
                    &context,
                    &oid,
                    &target,
                    &changes,
                )
                .await;
                if cancel.is_cancelled() || !slot.is_current(slot_gen) {
                    None
                } else {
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
                    if cancel.is_cancelled() || !slot.is_current(slot_gen) {
                        None
                    } else {
                        Some(result)
                    }
                }
            };
            let Some(result) = result else {
                let _ = app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, _| tab.finish_diff_load(&target, diff_generation));
                    }
                });
                return;
            };
            let _ = app.update(cx, |app, cx| {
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

    pub fn load_commit_files(
        &mut self,
        tab: Entity<RepoTab>,
        oid: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, generation, worktree)) = tab.update(cx, |tab, _| {
            let context = tab.snapshot.as_ref()?.context.clone();
            if !tab.begin_commit_files_load(oid) {
                return None;
            }
            Some((tab.id, context, tab.generation, tab.active_worktree.clone()))
        }) else {
            return;
        };
        let slot = self.git_slots.commit_files.clone();
        let slot_gen = slot.next();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.read.load_commit_files(context, oid).await;
            if !slot.is_current(slot_gen) {
                let _ = app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(id, cx) {
                        current.update(cx, |tab, _| tab.finish_commit_files_load(oid));
                    }
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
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
                    if app.detached_diff_host.is_some()
                        && current.read(cx).selected_commit() == Some(oid)
                        && current.read(cx).comparison_target().is_none()
                        && current.read(cx).selected_commit_path().is_none()
                    {
                        app.detached_auto_select_commit_file(current, oid, cx);
                    } else {
                        app.sync_commit_file_tree(cx);
                        if app.file_tree_diff.diff_multi_file {
                            app.load_active_multi_file_diff_without_scroll(cx);
                        }
                    }
                }
            });
        })
        .detach();
    }
}
