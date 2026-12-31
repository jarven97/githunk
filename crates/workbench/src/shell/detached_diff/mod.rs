mod local_search;
mod model;
mod repo_render;
mod scratch_actions;
mod scratch_render;
#[cfg(test)]
mod tests;
mod window_view;

pub use model::*;
pub use window_view::DetachedDiffWindowView;

use super::*;

impl AppShell {
    /// Opens (or activates) the Independent Diff & Compare window in Scratch
    /// Compare mode. On non-desktop hosts (WASM), falls back to a dedicated
    /// `AppTabId::Plugin("compare")` tab.
    pub fn open_scratch_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.detached_diff.mode = DetachedDiffMode::Scratch;
        self.open_or_focus_detached_diff_window(DetachedDiffMode::Scratch, None, window, cx);
    }

    /// Pops the active repository's Diff view out into the Independent Diff
    /// window (JetBrains-style) and immediately restores the main window to
    /// `CenterView::Graph`.
    pub fn pop_out_active_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            self.open_scratch_compare(window, cx);
            return;
        };
        let tab_id = tab.read(cx).id;
        let snapshot = self.build_detached_repo_snapshot(&tab, cx);
        self.detached_diff.mode = DetachedDiffMode::Repository;
        self.detached_diff.bound_tab_id = Some(tab_id);
        self.detached_diff.follow = true;
        // Restore Commit Graph in the main window immediately so the user can
        // browse history/files while inspecting the diff side-by-side.
        self.show_graph(cx);
        self.open_or_focus_detached_diff_window(
            DetachedDiffMode::Repository,
            Some(snapshot),
            window,
            cx,
        );
    }

    /// Closes the Independent Diff window (or WASM fallback tab) and docks the
    /// diff view back into the main window's center pane.
    pub fn dock_back_detached_diff(&mut self, cx: &mut Context<Self>) {
        let bound_tab_id = self.detached_diff.bound_tab_id;
        let restore_snapshot = self
            .detached_diff
            .view
            .as_ref()
            .and_then(|v| v.read(cx).repo_snapshot.clone());
        if let Some(handle) = self.detached_diff.window.take() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
        if self.detached_diff.web_tab_open
            && let Some(index) = self.app_tab_index(AppTabId::Plugin(COMPARE_TAB_PLUGIN_ID))
        {
            self.close_tab(index, cx);
        }
        self.detached_diff.clear();
        if let Some(tab_id) = bound_tab_id {
            if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id)) {
                self.activate_app_tab(index, cx);
            }
            if let Some(tab) = self.repository_tab(tab_id, cx) {
                if let Some(snap) = restore_snapshot {
                    match snap.target {
                        Some(ActiveDiff::WorkingTree { path }) => {
                            let staged = snap.change_is_staged;
                            tab.update(cx, |tab, cx| {
                                if staged {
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
                        Some(ActiveDiff::Commit { path, .. }) => {
                            tab.update(cx, |tab, cx| {
                                tab.select_commit_path(path);
                                tab.error = None;
                                cx.notify();
                            });
                            self.sync_commit_file_tree(cx);
                            self.load_commit_diff(tab, cx);
                        }
                        Some(ActiveDiff::Comparison { path, .. }) => {
                            tab.update(cx, |tab, cx| {
                                tab.select_comparison_path(path);
                                tab.error = None;
                                cx.notify();
                            });
                            self.sync_commit_file_tree(cx);
                            self.load_comparison_diff(tab, cx);
                        }
                        None => {
                            self.load_active_diff(tab, cx);
                        }
                    }
                } else {
                    self.load_active_diff(tab, cx);
                }
            }
        }
        cx.notify();
    }

    /// Called when the detached OS window or fallback tab is closed by the user.
    pub fn handle_detached_window_closed(&mut self, cx: &mut Context<Self>) {
        self.detached_diff.clear();
        cx.notify();
    }

    /// Cleans up bound repo state when a repository tab is closed. If the
    /// detached window is following the closed tab, switches it cleanly to
    /// Scratch mode (or clears its snapshot) instead of leaving stale state.
    pub fn handle_repo_tab_closed_for_detached_diff(
        &mut self,
        tab_id: u64,
        cx: &mut Context<Self>,
    ) {
        if self.detached_diff.bound_tab_id != Some(tab_id) {
            return;
        }
        self.detached_diff.bound_tab_id = None;
        if let Some(view) = self.detached_diff.view.clone() {
            view.update(cx, |view, cx| {
                view.detach_repo_binding(cx);
            });
        }
    }

    /// Returns true if file/commit clicks in `tab_id` should update the
    /// detached Diff window in Follow mode rather than covering the main
    /// window's Commit Graph.
    pub fn should_route_diff_to_detached_window(&self, tab_id: u64, cx: &App) -> bool {
        self.detached_diff.should_route_diff(tab_id, cx)
    }

    /// Pushes the latest diff & changed-files snapshot for `tab_id` to the
    /// detached window when it is open in Repository + Follow mode and bound to
    /// `tab_id`.
    pub fn sync_detached_repo_diff_if_open(
        &mut self,
        tab_id: u64,
        preserve_scroll: bool,
        cx: &mut Context<Self>,
    ) {
        let explicit_allowed = self.detached_diff.pending_explicit_sync
            && self.detached_diff.is_open(cx)
            && self.detached_diff.bound_tab_id == Some(tab_id);
        if !self.detached_diff.should_route_diff(tab_id, cx) && !explicit_allowed {
            return;
        }
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        let Some(view) = self.detached_diff.view.clone() else {
            return;
        };
        let snapshot = self.build_detached_repo_snapshot(&tab, cx);
        if !snapshot.loading {
            self.detached_diff.pending_explicit_sync = false;
        }
        view.update(cx, |view, cx| {
            view.apply_repo_snapshot(snapshot, preserve_scroll, cx);
        });
    }

    /// Explicitly refreshes the detached window from its bound repository tab
    /// (used when switching from Pin -> Follow or after hunk/file actions
    /// initiated inside the detached window).
    pub fn force_sync_detached_repo_diff(&mut self, preserve_scroll: bool, cx: &mut Context<Self>) {
        let Some(tab_id) = self.detached_diff.bound_tab_id else {
            return;
        };
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        let Some(view) = self.detached_diff.view.clone() else {
            return;
        };
        let snapshot = self.build_detached_repo_snapshot(&tab, cx);
        view.update(cx, |view, cx| {
            view.apply_repo_snapshot(snapshot, preserve_scroll, cx);
        });
    }

    pub fn set_detached_diff_mode_state(&mut self, mode: DetachedDiffMode, cx: &mut Context<Self>) {
        self.detached_diff.mode = mode;
        if mode == DetachedDiffMode::Repository {
            if self.detached_diff.bound_tab_id.is_none()
                && let Some(tab) = self.active_tab()
            {
                self.detached_diff.bound_tab_id = Some(tab.read(cx).id);
            }
            self.force_sync_detached_repo_diff(true, cx);
        }
        cx.notify();
    }

    pub fn set_detached_diff_follow_state(&mut self, follow: bool, cx: &mut Context<Self>) {
        self.detached_diff.follow = follow;
        if follow {
            self.force_sync_detached_repo_diff(true, cx);
        }
        cx.notify();
    }

    pub fn step_detached_repo_file(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(tab_id) = self.detached_diff.bound_tab_id else {
            return;
        };
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        let snapshot = self.build_detached_repo_snapshot(&tab, cx);
        if snapshot.files.is_empty() {
            return;
        }
        let len = snapshot.files.len() as isize;
        let current = snapshot.active_file_index.unwrap_or(0) as isize;
        let next = (current + delta).rem_euclid(len) as usize;
        if let Some(entry) = snapshot.files.get(next).cloned() {
            self.select_detached_repo_file(entry, cx);
        }
    }

    pub fn select_detached_repo_file(
        &mut self,
        entry: DetachedRepoFileEntry,
        cx: &mut Context<Self>,
    ) {
        let Some(tab_id) = self.detached_diff.bound_tab_id else {
            return;
        };
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        self.detached_diff.pending_explicit_sync = true;
        let was_graph = tab.read(cx).center_view() == CenterView::Graph;
        match entry.kind {
            DetachedRepoFileKind::WorkingTreeUnstaged => {
                tab.update(cx, |tab, cx| {
                    tab.select(entry.path.clone());
                    if was_graph {
                        tab.show_graph();
                    }
                    tab.error = None;
                    cx.notify();
                });
                self.sync_file_tree(cx);
                self.load_diff(tab, cx);
            }
            DetachedRepoFileKind::WorkingTreeStaged => {
                tab.update(cx, |tab, cx| {
                    tab.select_staged(entry.path.clone());
                    if was_graph {
                        tab.show_graph();
                    }
                    tab.error = None;
                    cx.notify();
                });
                self.sync_file_tree(cx);
                self.load_diff(tab, cx);
            }
            DetachedRepoFileKind::Commit => {
                tab.update(cx, |tab, cx| {
                    tab.select_commit_path(entry.path.clone());
                    if was_graph {
                        tab.show_graph();
                    }
                    tab.error = None;
                    cx.notify();
                });
                self.sync_commit_file_tree(cx);
                self.load_commit_diff(tab, cx);
            }
            DetachedRepoFileKind::Comparison => {
                tab.update(cx, |tab, cx| {
                    tab.select_comparison_path(entry.path.clone());
                    if was_graph {
                        tab.show_graph();
                    }
                    tab.error = None;
                    cx.notify();
                });
                self.sync_commit_file_tree(cx);
                self.load_comparison_diff(tab, cx);
            }
        }
        self.force_sync_detached_repo_diff(false, cx);
    }

    pub fn detached_diff_stage_active_file(&mut self, cx: &mut Context<Self>) {
        let Some(tab_id) = self.detached_diff.bound_tab_id else {
            return;
        };
        self.detached_diff.pending_explicit_sync = true;
        if self.active_tab().is_some_and(|t| t.read(cx).id == tab_id) {
            self.stage_selected(cx);
            return;
        }
        if let Some(tab) = self.repository_tab(tab_id, cx)
            && let Some(change) = tab.read(cx).selected_change().cloned()
        {
            let staged = change.is_staged();
            self.stage_path(change.path, staged, cx);
        }
    }

    pub fn detached_diff_apply_hunk_patch(
        &mut self,
        patch: String,
        kind: PartialPatchKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab_id) = self.detached_diff.bound_tab_id else {
            return;
        };
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        self.detached_diff.pending_explicit_sync = true;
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

    pub fn detached_diff_set_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        self.file_tree_diff.diff_mode = mode;
        self.for_each_cached_diff_state(|state| {
            state.update(cx, |s, cx| s.set_mode(mode, cx));
        });
        self.settings_form.settings.diff_mode = mode;
        self.save_settings();
        cx.notify();
    }

    pub fn detached_diff_toggle_full_context(&mut self, cx: &mut Context<Self>) {
        self.file_tree_diff.diff_full_context = !self.file_tree_diff.diff_full_context;
        self.settings_form.settings.diff_full_context = self.file_tree_diff.diff_full_context;
        self.save_settings();
        cx.notify();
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
        let files = collect_repo_file_entries(tab_ref, target.as_ref());
        let active_file_index = files.iter().position(|entry| entry.is_selected);

        DetachedRepoSnapshot {
            tab_id: tab_ref.id,
            repo_name,
            worktree: tab_ref.active_worktree.clone(),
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
            files,
            active_file_index,
            busy: tab_ref.busy.is_some(),
            error: tab_ref.error.clone(),
            loading: active_diff.is_none() && tab_ref.error.is_none() && tab_ref.active_diff_target().is_some(),
        }
    }

    pub fn render_compare_fallback_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = if let Some(view) = self.detached_diff.view.clone() {
            view
        } else {
            let app = cx.weak_entity();
            let mode = self.detached_diff.mode;
            let snapshot = self
                .detached_diff
                .bound_tab_id
                .and_then(|id| self.repository_tab(id, cx))
                .map(|tab| self.build_detached_repo_snapshot(&tab, cx));
            let diff_mode = self.file_tree_diff.diff_mode;
            let full_context = self.file_tree_diff.diff_full_context;
            let view = cx.new(|cx| {
                DetachedDiffWindowView::new(
                    app,
                    mode,
                    snapshot,
                    diff_mode,
                    full_context,
                    false,
                    window,
                    cx,
                )
            });
            self.detached_diff.view = Some(view.clone());
            self.detached_diff.web_tab_open = true;
            view
        };
        div().size_full().child(view).into_any_element()
    }

    fn open_or_focus_detached_diff_window(
        &mut self,
        mode: DetachedDiffMode,
        snapshot: Option<DetachedRepoSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Non-desktop / WASM fallback: open an independent tab rendering the
        // exact same `DetachedDiffWindowView`.
        if !self.host.capabilities().is_desktop {
            self.detached_diff.web_tab_open = true;
            if let Some(view) = self.detached_diff.view.clone() {
                view.update(cx, |view, cx| {
                    view.set_mode(mode, window, cx);
                    if let Some(snap) = snapshot {
                        view.apply_repo_snapshot(snap, false, cx);
                    }
                });
            } else {
                let app = cx.weak_entity();
                let diff_mode = self.file_tree_diff.diff_mode;
                let full_context = self.file_tree_diff.diff_full_context;
                let view = cx.new(|cx| {
                    DetachedDiffWindowView::new(
                        app,
                        mode,
                        snapshot,
                        diff_mode,
                        full_context,
                        false,
                        window,
                        cx,
                    )
                });
                self.detached_diff.view = Some(view);
            }
            self.open_tool_tab(AppTabId::Plugin(COMPARE_TAB_PLUGIN_ID), cx);
            return;
        }

        // Desktop: reuse & activate existing secondary OS window if alive.
        if let Some(handle) = self.detached_diff.window
            && cx.windows().contains(&handle)
        {
            if let Some(view) = self.detached_diff.view.clone() {
                let _ = handle.update(cx, |_, win, cx| {
                    view.update(cx, |view, cx| {
                        view.set_mode(mode, win, cx);
                        if let Some(snap) = snapshot {
                            view.apply_repo_snapshot(snap, false, cx);
                        }
                    });
                    win.activate_window();
                });
                return;
            }
            let _ = handle.update(cx, |_, win, _| win.activate_window());
            return;
        }

        // Open a new native secondary OS window on the same display.
        let display_id = window.display(cx).map(|display| display.id());
        let bounds = WindowBounds::Windowed(gpui_kit::Bounds::centered(
            display_id,
            size(px(1180.), px(780.)),
            cx,
        ));
        let title = match mode {
            DetachedDiffMode::Repository => t!("compare.window_title_diff").to_string(),
            DetachedDiffMode::Scratch => t!("compare.window_title").to_string(),
        };
        let options = WindowOptions {
            window_bounds: Some(bounds),
            window_min_size: Some(size(px(680.), px(460.))),
            titlebar: Some(gpui_kit::TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            ..Default::default()
        };
        let app_weak = cx.weak_entity();
        let diff_mode = self.file_tree_diff.diff_mode;
        let full_context = self.file_tree_diff.diff_full_context;
        let open_task = gpui_kit::open_window(options, cx, move |win, cx| {
            let zoom = current_ui_zoom(cx);
            win.set_rem_size(BASE_REM_SIZE * zoom);
            let app_on_close = app_weak.clone();
            win.on_window_should_close(cx, move |_, cx| {
                app_on_close
                    .update(cx, |app, cx| app.handle_detached_window_closed(cx))
                    .ok();
                true
            });
            cx.new(|cx| {
                DetachedDiffWindowView::new(
                    app_weak,
                    mode,
                    snapshot,
                    diff_mode,
                    full_context,
                    true,
                    win,
                    cx,
                )
            })
        });
        let app_after = cx.weak_entity();
        cx.spawn(async move |_, cx| match open_task.await {
            Ok((handle, view)) => {
                let _ = app_after.update(cx, |app, cx| {
                    app.detached_diff.window = Some(handle);
                    app.detached_diff.view = Some(view);
                    cx.notify();
                });
            }
            Err(error) => {
                log::error!("Could not open detached diff window: {error}");
            }
        })
        .detach();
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
