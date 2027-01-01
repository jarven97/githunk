use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::{FileChange, SubmoduleConflictResolution};
use githunk_ui::state::repo_tab::ActiveDiff;
use gpui_kit::{App, ClipboardItem, Context, Entity, Window};

use crate::shell::{
    AppShell, AppTabId, PartialPatchKind, RepoTab,
    diff_trees::{
        load_commit_changes_diff, load_comparison_changes_diff, load_worktree_changes_diff,
    },
};

use super::model::{
    DetachedRepoContext, DetachedRepoFileEntry, DetachedRepoFileKind, DetachedRepoSnapshot,
};

impl AppShell {
    /// Loads a single file's diff asynchronously directly into the specified
    /// detached Repository Diff window without mutating the main window's `RepoTab`.
    pub fn load_detached_repo_window_diff(
        &mut self,
        window_id: u64,
        entry: DetachedRepoFileEntry,
        cx: &mut Context<Self>,
    ) {
        let Some(slot) = self.detached_diff.repo_window(window_id) else {
            return;
        };
        let tab_id = slot.tab_id;
        let view = slot.view.clone();
        let snapshot_context = view.read(cx).snapshot().context.clone();
        let raw_changes = view.read(cx).snapshot().raw_changes.clone();

        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        let Some(repo_context) = tab.read(cx).snapshot.as_ref().map(|s| s.context.clone()) else {
            return;
        };
        let Some(read_service) = self.bundle_for_tab(&tab, cx).map(|b| Rc::clone(&b.read)) else {
            return;
        };

        let matching_change = raw_changes
            .iter()
            .find(|c| c.path == entry.path)
            .cloned()
            .unwrap_or_else(|| FileChange {
                path: entry.path.clone(),
                old_path: entry.old_path.clone(),
                staged: (entry.kind == DetachedRepoFileKind::WorkingTreeStaged)
                    .then_some(entry.status),
                unstaged: (entry.kind == DetachedRepoFileKind::WorkingTreeUnstaged)
                    .then_some(entry.status),
            });

        let target = match &snapshot_context {
            DetachedRepoContext::WorkingTree => ActiveDiff::WorkingTree {
                path: entry.path.clone(),
            },
            DetachedRepoContext::Commit { oid, .. } => ActiveDiff::Commit {
                oid: *oid,
                path: entry.path.clone(),
            },
            DetachedRepoContext::Comparison { comparison, .. } => ActiveDiff::Comparison {
                comparison: *comparison,
                path: entry.path.clone(),
            },
        };
        let staged = entry.kind == DetachedRepoFileKind::WorkingTreeStaged;

        cx.spawn(async move |_, cx| {
            let result = match snapshot_context {
                DetachedRepoContext::WorkingTree => {
                    load_worktree_changes_diff(
                        read_service,
                        &repo_context,
                        &target,
                        &[matching_change],
                        staged,
                    )
                    .await
                }
                DetachedRepoContext::Commit { oid, .. } => {
                    load_commit_changes_diff(
                        read_service,
                        &repo_context,
                        &oid,
                        &target,
                        &[matching_change],
                    )
                    .await
                }
                DetachedRepoContext::Comparison { comparison, .. } => {
                    load_comparison_changes_diff(
                        read_service,
                        &repo_context,
                        comparison,
                        &entry.path,
                        &[matching_change],
                    )
                    .await
                }
            };
            view.update(cx, |v, cx| {
                v.apply_loaded_file_diff(&entry, target, result, cx);
            });
        })
        .detach();
    }

    /// Batch-loads all files in the detached window's current scope into its
    /// isolated `DiffState` for Multi-File Diff View, without mutating the main
    /// window's `RepoTab` or caches.
    pub fn load_detached_repo_window_multi_file_diff(
        &mut self,
        window_id: u64,
        req_gen: u64,
        cx: &mut Context<Self>,
    ) {
        const MAX_FILES: usize = 64;
        const BATCH_SIZE: usize = 32;

        let Some(slot) = self.detached_diff.repo_window(window_id) else {
            return;
        };
        let tab_id = slot.tab_id;
        let view = slot.view.clone();
        let (snapshot_context, staged, selected_path, scope_changes, canonical_order, inline_unit) = {
            let v = view.read(cx);
            (
                v.snapshot().context.clone(),
                v.snapshot().change_is_staged,
                v.snapshot().path.clone(),
                v.multi_file_scope_changes(),
                v.multi_file_canonical_order(),
                v.inline_mode.to_inline_unit(),
            )
        };
        if scope_changes.len() <= 1 {
            view.update(cx, |v, cx| v.finish_multi_file_load(req_gen, cx));
            return;
        }
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            view.update(cx, |v, cx| v.finish_multi_file_load(req_gen, cx));
            return;
        };
        let Some(repo_context) = tab.read(cx).snapshot.as_ref().map(|s| s.context.clone()) else {
            view.update(cx, |v, cx| v.finish_multi_file_load(req_gen, cx));
            return;
        };
        let Some(read_service) = self.bundle_for_tab(&tab, cx).map(|b| Rc::clone(&b.read)) else {
            view.update(cx, |v, cx| v.finish_multi_file_load(req_gen, cx));
            return;
        };

        let mut preload_changes: Vec<FileChange> =
            scope_changes.iter().take(MAX_FILES).cloned().collect();
        if let Some(sel) = selected_path.as_deref()
            && let Some(pos) = scope_changes.iter().position(|c| c.path == sel)
            && pos >= MAX_FILES
            && let Some(last) = preload_changes.last_mut()
        {
            *last = scope_changes[pos].clone();
        }
        // Prioritize the currently selected file so batch 1 renders it first.
        if let Some(sel) = selected_path.as_deref()
            && let Some(pos) = preload_changes.iter().position(|c| c.path == sel)
            && pos > 0
        {
            let first = preload_changes.remove(pos);
            preload_changes.insert(0, first);
        }

        let total = preload_changes.len();
        let synthetic_target = match &snapshot_context {
            DetachedRepoContext::WorkingTree => ActiveDiff::WorkingTree {
                path: PathBuf::from("__all__"),
            },
            DetachedRepoContext::Commit { oid, .. } => ActiveDiff::Commit {
                oid: *oid,
                path: PathBuf::from("__all__"),
            },
            DetachedRepoContext::Comparison { comparison, .. } => ActiveDiff::Comparison {
                comparison: *comparison,
                path: PathBuf::from("__all__"),
            },
        };

        cx.spawn(async move |_, cx| {
            let mut loaded_count = 0usize;
            let mut is_first_batch = true;
            let mut accumulated_patch = String::new();
            let mut accumulated_added = 0u32;
            let mut accumulated_removed = 0u32;

            for batch in preload_changes.chunks(BATCH_SIZE) {
                let result = match &snapshot_context {
                    DetachedRepoContext::WorkingTree => {
                        load_worktree_changes_diff(
                            Rc::clone(&read_service),
                            &repo_context,
                            &synthetic_target,
                            batch,
                            staged,
                        )
                        .await
                    }
                    DetachedRepoContext::Commit { oid, .. } => {
                        load_commit_changes_diff(
                            Rc::clone(&read_service),
                            &repo_context,
                            oid,
                            &synthetic_target,
                            batch,
                        )
                        .await
                    }
                    DetachedRepoContext::Comparison { comparison, .. } => {
                        load_comparison_changes_diff(
                            Rc::clone(&read_service),
                            &repo_context,
                            *comparison,
                            Path::new("__all__"),
                            batch,
                        )
                        .await
                    }
                };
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
                view.update(cx, |v, cx| {
                    if v.multi_file_gen() != req_gen || !v.multi_file_active() {
                        should_stop = true;
                        return;
                    }
                    match result {
                        Ok((diff, mut files)) => {
                            let ov = if !diff.full_patch.is_empty() {
                                diff.full_patch.as_str()
                            } else {
                                diff.patch.as_str()
                            };
                            if !ov.is_empty() {
                                if !accumulated_patch.is_empty() {
                                    accumulated_patch.push('\n');
                                }
                                accumulated_patch.push_str(ov);
                            }
                            accumulated_added += diff.added;
                            accumulated_removed += diff.removed;
                            loaded_count = (loaded_count + batch_len).min(total);
                            if is_first_batch {
                                let order_map: std::collections::HashMap<&str, usize> =
                                    canonical_order
                                        .iter()
                                        .enumerate()
                                        .map(|(i, p)| (p.as_str(), i))
                                        .collect();
                                files.sort_by_key(|f| {
                                    order_map
                                        .get(f.path.as_str())
                                        .copied()
                                        .unwrap_or(usize::MAX)
                                });
                            }
                            let combined = Arc::new(accumulated_patch.clone());
                            v.apply_multi_file_batch(
                                req_gen,
                                is_first_batch,
                                files,
                                &canonical_order,
                                combined,
                                accumulated_added,
                                accumulated_removed,
                                loaded_count,
                                total,
                                cx,
                            );
                            if is_first_batch {
                                is_first_batch = false;
                            }
                        }
                        Err(err) => {
                            v.fail_multi_file_load(req_gen, err, cx);
                            should_stop = true;
                        }
                    }
                });
                if should_stop {
                    return;
                }
            }
            view.update(cx, |v, cx| v.finish_multi_file_load(req_gen, cx));
        })
        .detach();
    }

    fn activate_tab_for_detached_window(&mut self, window_id: u64, cx: &mut Context<Self>) -> bool {
        let Some(tab_id) = self.detached_diff.repo_window(window_id).map(|s| s.tab_id) else {
            return false;
        };
        if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id))
            && self.active_tab().map(|t| t.read(cx).id) != Some(tab_id)
        {
            self.activate_app_tab(index, cx);
        }
        true
    }

    pub fn detached_repo_stage_all(&mut self, window_id: u64, cx: &mut Context<Self>) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.stage_all(cx);
        }
    }

    pub fn detached_repo_unstage_all(&mut self, window_id: u64, cx: &mut Context<Self>) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.unstage_all(cx);
        }
    }

    pub fn detached_repo_discard_all(
        &mut self,
        window_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.confirm_discard_all(window, cx);
        }
    }

    pub fn detached_repo_stage_file(
        &mut self,
        window_id: u64,
        path: PathBuf,
        unstage: bool,
        cx: &mut Context<Self>,
    ) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.stage_path(path, unstage, cx);
        }
    }

    pub fn detached_repo_stage_dir(
        &mut self,
        window_id: u64,
        dir: PathBuf,
        unstage: bool,
        cx: &mut Context<Self>,
    ) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.stage_directory(dir, unstage, cx);
        }
    }

    pub fn detached_repo_discard_file(
        &mut self,
        window_id: u64,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.confirm_discard_path(path, window, cx);
        }
    }

    pub fn detached_repo_stash_path(
        &mut self,
        window_id: u64,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.stash_path(path, cx);
        }
    }

    pub fn detached_repo_stash_dir(
        &mut self,
        window_id: u64,
        dir: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.stash_directory(dir, cx);
        }
    }

    pub fn detached_repo_ignore_pattern(
        &mut self,
        window_id: u64,
        pattern: String,
        cx: &mut Context<Self>,
    ) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.ignore_path_pattern(pattern, cx);
        }
    }

    pub fn detached_repo_create_patch(
        &mut self,
        window_id: u64,
        path: PathBuf,
        staged: bool,
        cx: &mut Context<Self>,
    ) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.create_patch_for_path(path, staged, cx);
        }
    }

    pub fn detached_repo_delete_path(
        &mut self,
        window_id: u64,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.confirm_delete_path(path, window, cx);
        }
    }

    pub fn detached_repo_resolve_submodule_conflict(
        &mut self,
        window_id: u64,
        path: PathBuf,
        resolution: SubmoduleConflictResolution,
        cx: &mut Context<Self>,
    ) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.resolve_submodule_conflict(path, resolution, cx);
        }
    }

    pub fn detached_repo_apply_hunk_patch(
        &mut self,
        window_id: u64,
        patch: String,
        kind: PartialPatchKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab_id) = self.detached_diff.repo_window(window_id).map(|s| s.tab_id) else {
            return;
        };
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        match kind {
            PartialPatchKind::Stage | PartialPatchKind::Unstage => {
                self.apply_partial_patch_on_tab(tab, patch, kind, cx);
            }
            PartialPatchKind::Discard => {
                if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id)) {
                    self.activate_app_tab(index, cx);
                }
                self.confirm_discard_patch(patch, window, cx);
            }
        }
    }

    pub fn detached_repo_copy_path(
        &mut self,
        window_id: u64,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(slot) = self.detached_diff.repo_window(window_id) else {
            return;
        };
        let full = slot.view.read(cx).snapshot().worktree.join(path);
        cx.write_to_clipboard(ClipboardItem::new_string(full.display().to_string()));
    }

    pub fn detached_repo_open_default(
        &mut self,
        window_id: u64,
        path: PathBuf,
        reveal: bool,
        cx: &mut Context<Self>,
    ) {
        if self.activate_tab_for_detached_window(window_id, cx) {
            self.open_worktree_path_default(path, reveal, cx);
        }
    }

    pub fn set_active_detached_diff_host_window(&self, window_id: Option<u64>) {
        self.diff_host.set_active_detached_window(window_id);
    }

    pub fn clear_active_detached_diff_host_window_if(&self, window_id: u64) {
        self.diff_host.clear_active_detached_window_if(window_id);
    }

    /// Collects the Code Review / plugin diff annotation overlay for a specific
    /// detached Repository Diff window using its already-borrowed snapshot and
    /// `DiffState` so GPUI never re-entrantly reads the view being rendered.
    pub fn detached_repo_annotation_layer(
        &self,
        snapshot: &DetachedRepoSnapshot,
        diff_state: Entity<githunk_diff::NativeDiffState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<githunk_ui::ui::DiffOverlayLayer> {
        let _diff_host_lease =
            self.diff_host
                .enter_detached_lease_with_snapshot(self, snapshot, diff_state, cx);
        self.plugins.collect_diff_overlay(window, cx)
    }

    /// Collects plugin code-surface context menu items (e.g. "Add Comment")
    /// for a detached Repository Diff window.
    pub fn detached_repo_code_menu_items(
        &self,
        window_id: u64,
        range: Option<&githunk_diff::DiffLineRange>,
        cx: &App,
    ) -> Vec<crate::plugin::UiItemContribution> {
        let _diff_host_lease = self.diff_host.enter_detached_lease(self, window_id, cx);
        let active_diff_target = self
            .plugins
            .services()
            .get::<crate::plugin::WorkbenchDiffHostKey>()
            .and_then(|host| host.active_diff_context(cx))
            .map(|ctx| ctx.target);
        let range_label = range.map(|r| {
            crate::shell::diff_trees::format_line_range_label(r.start(), r.end())
        });
        let menu_context = crate::plugin::CodeMenuContext {
            diff_selection_range_label: range_label,
            diff_selection_available: range.is_some(),
            diff_is_conflict: false,
            active_diff_target,
        };
        self.code_context_menu_items(&menu_context, cx)
    }

    /// Dispatches a plugin code-surface action (e.g. "Add Comment") triggered
    /// from a detached Repository Diff window's context menu.
    pub fn detached_repo_dispatch_diff_action(
        &mut self,
        window_id: u64,
        action_id: &str,
        anchor: Option<&crate::plugin::DiffAnchor>,
        code_excerpt: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.diff_host.set_active_detached_window(Some(window_id));
        let _diff_host_lease = self.diff_host.enter_detached_lease(self, window_id, cx);
        let ctx = self.build_plugin_context(cx);
        if let Some(anchor) = anchor
            && self.plugins.dispatch_diff_selection_action(
                action_id,
                anchor,
                code_excerpt,
                ctx,
                window,
                cx,
            )
        {
            return true;
        }
        let ctx = self.build_plugin_context(cx);
        self.plugins.dispatch_command(action_id, ctx, window, cx);
        true
    }

    pub fn build_detached_repo_snapshot(
        &self,
        tab: &Entity<RepoTab>,
        cx: &App,
    ) -> DetachedRepoSnapshot {
        let tab_ref = tab.read(cx);
        let (root_path, alias) = self.resolve_repo_tab_identity(tab_ref);
        let repo_name = alias.map(str::to_owned).unwrap_or_else(|| {
            root_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| root_path.display().to_string())
        });
        let target = tab_ref.active_diff_target();
        let path = target.as_ref().map(|t| t.path().to_path_buf());
        let is_working_tree = matches!(target, Some(ActiveDiff::WorkingTree { .. }));
        let active_diff = match target.as_ref() {
            Some(ActiveDiff::Comparison { .. }) => tab_ref.comparison_diff().cloned(),
            _ => tab_ref.diff().cloned(),
        };
        let change = is_working_tree
            .then(|| tab_ref.selected_change().cloned())
            .flatten();

        let (context, raw_changes) = match target.as_ref() {
            Some(ActiveDiff::Commit { oid, .. }) => {
                let short_sha = oid
                    .iter()
                    .take(4)
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>();
                let raw = tab_ref
                    .commit_files(*oid)
                    .map(|s| s.to_vec())
                    .unwrap_or_default();
                (
                    DetachedRepoContext::Commit {
                        oid: *oid,
                        short_sha,
                    },
                    raw,
                )
            }
            Some(ActiveDiff::Comparison { comparison, .. }) => {
                let label = t!("diff.context_compare").to_string();
                let raw = tab_ref
                    .comparison_files(*comparison)
                    .map(|s| s.to_vec())
                    .unwrap_or_default();
                (
                    DetachedRepoContext::Comparison {
                        comparison: *comparison,
                        label,
                    },
                    raw,
                )
            }
            _ => (DetachedRepoContext::WorkingTree, tab_ref.changes().to_vec()),
        };

        let files = collect_repo_file_entries(tab_ref, target.as_ref());
        let active_file_index = files.iter().position(|entry| entry.is_selected);
        let submodules = tab_ref
            .snapshot
            .as_ref()
            .map(|s| s.submodules.clone())
            .unwrap_or_default();
        let in_conflict = tab_ref.merge_head().is_some()
            || tab_ref.changes().iter().any(|c| c.is_conflict());

        DetachedRepoSnapshot {
            tab_id: tab_ref.id,
            repo_name,
            worktree: tab_ref.active_worktree.clone(),
            context,
            target,
            path,
            old_path: active_diff.as_ref().and_then(|d| d.old_path.clone()),
            is_working_tree,
            has_change: change.is_some(),
            change_is_staged: change.as_ref().is_some_and(|c| c.is_staged()),
            added: active_diff.as_ref().map_or(0, |d| d.added),
            removed: active_diff.as_ref().map_or(0, |d| d.removed),
            patch: active_diff
                .as_ref()
                .map(|d| Arc::clone(&d.patch))
                .unwrap_or_else(|| Arc::new(String::new())),
            full_patch: active_diff
                .as_ref()
                .map(|d| Arc::clone(&d.full_patch))
                .unwrap_or_else(|| Arc::new(String::new())),
            raw_changes,
            submodules,
            in_conflict,
            files,
            active_file_index,
            busy: tab_ref.busy.is_some(),
            error: tab_ref.error.clone(),
            loading: active_diff.is_none()
                && tab_ref.error.is_none()
                && tab_ref.active_diff_target().is_some(),
        }
    }
}

fn collect_repo_file_entries(
    tab: &RepoTab,
    target: Option<&ActiveDiff>,
) -> Vec<DetachedRepoFileEntry> {
    let mut entries = Vec::new();
    match target {
        Some(ActiveDiff::Comparison { comparison, path }) => {
            if let Some(files) = tab.comparison_files(*comparison) {
                for file in files {
                    let status = file
                        .staged
                        .or(file.unstaged)
                        .unwrap_or(githunk_core::ChangeKind::Modified);
                    entries.push(DetachedRepoFileEntry {
                        path: file.path.clone(),
                        old_path: file.old_path.clone(),
                        kind: DetachedRepoFileKind::Comparison,
                        status,
                        is_selected: file.path == *path,
                    });
                }
            }
        }
        Some(ActiveDiff::Commit { oid, path }) => {
            if let Some(files) = tab.commit_files(*oid) {
                for file in files {
                    let status = file
                        .staged
                        .or(file.unstaged)
                        .unwrap_or(githunk_core::ChangeKind::Modified);
                    entries.push(DetachedRepoFileEntry {
                        path: file.path.clone(),
                        old_path: file.old_path.clone(),
                        kind: DetachedRepoFileKind::Commit,
                        status,
                        is_selected: file.path == *path,
                    });
                }
            }
        }
        _ => {
            let selected_path = tab.selected_path();
            let selected_staged = tab.selected_change_is_staged();
            for change in tab.changes() {
                if let Some(status) = change.unstaged {
                    entries.push(DetachedRepoFileEntry {
                        path: change.path.clone(),
                        old_path: change.old_path.clone(),
                        kind: DetachedRepoFileKind::WorkingTreeUnstaged,
                        status,
                        is_selected: !selected_staged
                            && selected_path == Some(change.path.as_path()),
                    });
                }
                if let Some(status) = change.staged {
                    entries.push(DetachedRepoFileEntry {
                        path: change.path.clone(),
                        old_path: change.old_path.clone(),
                        kind: DetachedRepoFileKind::WorkingTreeStaged,
                        status,
                        is_selected: selected_staged
                            && selected_path == Some(change.path.as_path()),
                    });
                }
            }
        }
    }
    entries
}
