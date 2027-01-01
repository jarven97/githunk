mod local_search;
mod model;
mod repo_diff_pane;
mod repo_tree;
mod repo_window;
mod scratch_actions;
mod scratch_render;
mod scratch_window;
#[cfg(test)]
mod tests;

pub use model::*;
pub use repo_window::DetachedRepoDiffWindowView;
pub use scratch_window::ScratchCompareWindowView;

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::TitleBar;

use super::*;
use super::diff_trees::{
    load_commit_changes_diff, load_comparison_changes_diff, load_worktree_changes_diff,
};

const DETACHED_WINDOW_MIN_WIDTH: f32 = 900.0;
const DETACHED_WINDOW_MIN_HEIGHT: f32 = 600.0;
const DETACHED_WINDOW_CASCADE_STEP: f32 = 28.0;

/// Computes desktop bounds for a detached Diff or Scratch Compare window,
/// matching the main window's generous proportions (~85% of visible display,
/// clamped to `1360..1760` × `860..1120`) and cascading multiple windows by
/// `+28px, +28px` while staying inside the display's visible area.
pub(crate) fn resolve_detached_window_bounds(
    visible: Option<Bounds<Pixels>>,
    cascade_index: usize,
) -> Bounds<Pixels> {
    let step = (cascade_index % 8) as f32 * DETACHED_WINDOW_CASCADE_STEP;
    let Some(display) = visible else {
        return Bounds::new(
            point(px(80.0 + step), px(60.0 + step)),
            size(px(1480.0), px(940.0)),
        );
    };
    let disp_x = f32::from(display.origin.x);
    let disp_y = f32::from(display.origin.y);
    let disp_w = f32::from(display.size.width).max(1.0);
    let disp_h = f32::from(display.size.height).max(1.0);

    let min_w = DETACHED_WINDOW_MIN_WIDTH.min(disp_w);
    let min_h = DETACHED_WINDOW_MIN_HEIGHT.min(disp_h);
    let width = (disp_w * 0.85)
        .clamp(1360.0, 1760.0)
        .min(disp_w)
        .max(min_w)
        .round();
    let height = (disp_h * 0.85)
        .clamp(860.0, 1120.0)
        .min(disp_h)
        .max(min_h)
        .round();

    let centered_x = disp_x + (disp_w - width) * 0.5;
    let centered_y = disp_y + (disp_h - height) * 0.5;
    let max_x = disp_x + (disp_w - width).max(0.0);
    let max_y = disp_y + (disp_h - height).max(0.0);
    let x = (centered_x + step).clamp(disp_x, max_x).round();
    let y = (centered_y + step).clamp(disp_y, max_y).round();
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn detached_window_options(
    title: String,
    bounds: Bounds<Pixels>,
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))] zoom: f32,
) -> WindowOptions {
    let mut options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(
            px(DETACHED_WINDOW_MIN_WIDTH),
            px(DETACHED_WINDOW_MIN_HEIGHT),
        )),
        ..TitleBar::window_options()
    };
    if let Some(titlebar) = &mut options.titlebar {
        titlebar.title = Some(title.into());
        #[cfg(target_os = "macos")]
        {
            titlebar.traffic_light_position =
                Some(githunk_ui::ui::titlebar::macos_traffic_light_position(zoom));
        }
    }
    options
}

impl AppShell {
    /// Opens (or activates) the single-instance Scratch Compare window from the
    /// Status Bar or Command Palette. On non-desktop hosts (WASM), opens a
    /// dedicated `AppTabId::Plugin("compare")` tab.
    pub fn open_scratch_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.host.capabilities().is_desktop {
            self.detached_diff.scratch_web_tab_open = true;
            if self.detached_diff.scratch_view.is_none() {
                let app = cx.weak_entity();
                let diff_mode = self.file_tree_diff.diff_mode;
                let full_context = self.file_tree_diff.diff_full_context;
                let view = cx.new(|cx| {
                    ScratchCompareWindowView::new(app, diff_mode, full_context, false, window, cx)
                });
                self.detached_diff.scratch_view = Some(view);
            }
            self.open_tool_tab(AppTabId::Plugin(COMPARE_TAB_PLUGIN_ID), cx);
            cx.notify();
            return;
        }

        // Enforce single-instance: if the Scratch Compare window is alive, focus it.
        if let Some(handle) = self.detached_diff.scratch_window
            && cx.windows().contains(&handle.into())
        {
            let _ = handle.update(cx, |_, win, _| win.activate_window());
            return;
        }
        self.detached_diff.scratch_window = None;
        self.detached_diff.scratch_view = None;

        let visible = window
            .display(cx)
            .or_else(|| cx.primary_display())
            .map(|d| d.visible_bounds());
        let bounds = resolve_detached_window_bounds(visible, 0);
        let zoom = current_ui_zoom(cx);
        let options =
            detached_window_options(t!("compare.window_title").to_string(), bounds, zoom);

        let app_weak = cx.weak_entity();
        let diff_mode = self.file_tree_diff.diff_mode;
        let full_context = self.file_tree_diff.diff_full_context;
        let captured: Rc<RefCell<Option<Entity<ScratchCompareWindowView>>>> =
            Rc::new(RefCell::new(None));
        let captured_for_build = Rc::clone(&captured);

        let open_task = cx.open_window(options, move |win, cx| {
            let zoom = current_ui_zoom(cx);
            win.set_rem_size(BASE_REM_SIZE * zoom);
            let app_on_close = app_weak.clone();
            win.on_window_should_close(cx, move |_, cx| {
                app_on_close
                    .update(cx, |app, cx| app.handle_scratch_window_closed(cx))
                    .ok();
                true
            });
            let view = cx.new(|cx| {
                ScratchCompareWindowView::new(app_weak, diff_mode, full_context, true, win, cx)
            });
            *captured_for_build.borrow_mut() = Some(view.clone());
            win.activate_window();
            cx.new(|cx| gpui_kit::base::Root::new(view, win, cx))
        });

        let app_after = cx.weak_entity();
        cx.spawn(async move |_, cx| match open_task.await {
            Ok(handle) => {
                let view = captured.borrow_mut().take();
                let _ = app_after.update(cx, |app, cx| {
                    app.detached_diff.scratch_window = Some(handle);
                    app.detached_diff.scratch_view = view;
                    cx.notify();
                });
            }
            Err(error) => {
                log::error!("Could not open scratch compare window: {error}");
            }
        })
        .detach();
    }

    /// Pops the active repository's Diff view out into a **new**, fully
    /// isolated Repository Diff window (multi-window capable) and restores the
    /// main window to `CenterView::Graph`.
    pub fn pop_out_active_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if !self.host.capabilities().is_desktop {
            // Non-desktop/WASM hosts do not support native OS secondary windows.
            return;
        }
        self.detached_diff.prune_dead_repo_windows(cx);
        let tab_id = tab.read(cx).id;
        let snapshot = self.build_detached_repo_snapshot(&tab, cx);
        let window_id = self.detached_diff.allocate_repo_window_id();
        let cascade_index = self.detached_diff.repo_windows.len();

        // Restore Commit Graph in the main window immediately so the user can
        // browse history/files freely while this detached window stays isolated.
        self.show_graph(cx);

        let visible = window
            .display(cx)
            .or_else(|| cx.primary_display())
            .map(|d| d.visible_bounds());
        let bounds = resolve_detached_window_bounds(visible, cascade_index);
        let zoom = current_ui_zoom(cx);
        let title = snapshot
            .path
            .as_ref()
            .map(|p| format!("{} — {}", p.display(), snapshot.repo_name))
            .unwrap_or_else(|| {
                format!(
                    "{} — {}",
                    snapshot.repo_name,
                    t!("compare.window_title_diff")
                )
            });
        let options = detached_window_options(title, bounds, zoom);

        let app_weak = cx.weak_entity();
        let diff_mode = self.file_tree_diff.diff_mode;
        let full_context = self.file_tree_diff.diff_full_context;
        let inline_mode = self.file_tree_diff.diff_inline_mode;
        let split_ratio = self.file_tree_diff.diff_split_ratio;
        let captured: Rc<RefCell<Option<Entity<DetachedRepoDiffWindowView>>>> =
            Rc::new(RefCell::new(None));
        let captured_for_build = Rc::clone(&captured);

        let open_task = cx.open_window(options, move |win, cx| {
            let zoom = current_ui_zoom(cx);
            win.set_rem_size(BASE_REM_SIZE * zoom);
            let app_on_close = app_weak.clone();
            win.on_window_should_close(cx, move |_, cx| {
                app_on_close
                    .update(cx, |app, cx| app.handle_repo_window_closed(window_id, cx))
                    .ok();
                true
            });
            let view = cx.new(|cx| {
                DetachedRepoDiffWindowView::new(
                    window_id,
                    app_weak,
                    snapshot,
                    diff_mode,
                    full_context,
                    inline_mode,
                    split_ratio,
                    true,
                    win,
                    cx,
                )
            });
            *captured_for_build.borrow_mut() = Some(view.clone());
            win.activate_window();
            cx.new(|cx| gpui_kit::base::Root::new(view, win, cx))
        });

        let app_after = cx.weak_entity();
        cx.spawn(async move |_, cx| match open_task.await {
            Ok(handle) => {
                if let Some(view) = captured.borrow_mut().take() {
                    let _ = app_after.update(cx, |app, cx| {
                        app.detached_diff.repo_windows.push(DetachedRepoWindowSlot {
                            id: window_id,
                            tab_id,
                            handle,
                            view,
                        });
                        cx.notify();
                    });
                }
            }
            Err(error) => {
                log::error!("Could not open detached repo diff window: {error}");
            }
        })
        .detach();
    }

    /// Docks a specific detached Repository Diff window back into the main
    /// window's center pane and closes that detached window.
    pub fn dock_back_detached_repo_window(&mut self, window_id: u64, cx: &mut Context<Self>) {
        let Some(slot) = self.detached_diff.remove_repo_window(window_id) else {
            return;
        };
        let restore_snapshot = slot.view.read(cx).snapshot().clone();
        let handle = slot.handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        });
        if let Some(index) = self.app_tab_index(AppTabId::Repository(slot.tab_id)) {
            self.activate_app_tab(index, cx);
        }
        if let Some(tab) = self.repository_tab(slot.tab_id, cx) {
            match restore_snapshot.target {
                Some(ActiveDiff::WorkingTree { path }) => {
                    let staged = restore_snapshot.change_is_staged;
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
        }
        cx.notify();
    }

    /// Command Palette / shortcut action: docks back the most recently opened
    /// detached Repository Diff window.
    pub fn dock_back_detached_diff(&mut self, cx: &mut Context<Self>) {
        self.detached_diff.prune_dead_repo_windows(cx);
        if let Some(window_id) = self.detached_diff.repo_windows.last().map(|s| s.id) {
            self.dock_back_detached_repo_window(window_id, cx);
        }
    }

    pub fn handle_repo_window_closed(&mut self, window_id: u64, cx: &mut Context<Self>) {
        self.detached_diff.remove_repo_window(window_id);
        cx.notify();
    }

    pub fn handle_scratch_window_closed(&mut self, cx: &mut Context<Self>) {
        self.detached_diff.clear_scratch();
        cx.notify();
    }

    /// Cleans up detached Repository Diff windows when their source repository
    /// tab is closed.
    pub fn handle_repo_tab_closed_for_detached_diff(
        &mut self,
        tab_id: u64,
        cx: &mut Context<Self>,
    ) {
        let mut to_close = Vec::new();
        self.detached_diff.repo_windows.retain(|slot| {
            if slot.tab_id == tab_id {
                to_close.push(slot.handle);
                false
            } else {
                true
            }
        });
        for handle in to_close {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
        cx.notify();
    }

    /// Loads a file's diff asynchronously directly into the specified detached
    /// Repository Diff window without mutating the main window's `RepoTab`.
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
            let _ = view.update(cx, |v, cx| {
                v.apply_loaded_file_diff(&entry, target, result, cx);
            });
        })
        .detach();
    }

    pub fn detached_repo_stage_file(
        &mut self,
        window_id: u64,
        path: PathBuf,
        unstage: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(tab_id) = self.detached_diff.repo_window(window_id).map(|s| s.tab_id) else {
            return;
        };
        if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id))
            && self.active_tab().map(|t| t.read(cx).id) != Some(tab_id)
        {
            self.activate_app_tab(index, cx);
        }
        self.stage_path(path, unstage, cx);
    }

    pub fn detached_repo_discard_file(
        &mut self,
        window_id: u64,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab_id) = self.detached_diff.repo_window(window_id).map(|s| s.tab_id) else {
            return;
        };
        if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id))
            && self.active_tab().map(|t| t.read(cx).id) != Some(tab_id)
        {
            self.activate_app_tab(index, cx);
        }
        self.confirm_discard_path(path, window, cx);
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
        let Some(tab_id) = self.detached_diff.repo_window(window_id).map(|s| s.tab_id) else {
            return;
        };
        if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id))
            && self.active_tab().map(|t| t.read(cx).id) != Some(tab_id)
        {
            self.activate_app_tab(index, cx);
        }
        self.open_worktree_path_default(path, reveal, cx);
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
            files,
            active_file_index,
            busy: tab_ref.busy.is_some(),
            error: tab_ref.error.clone(),
            loading: active_diff.is_none()
                && tab_ref.error.is_none()
                && tab_ref.active_diff_target().is_some(),
        }
    }

    pub fn render_compare_fallback_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = if let Some(view) = self.detached_diff.scratch_view.clone() {
            view
        } else {
            let app = cx.weak_entity();
            let diff_mode = self.file_tree_diff.diff_mode;
            let full_context = self.file_tree_diff.diff_full_context;
            let view = cx.new(|cx| {
                ScratchCompareWindowView::new(app, diff_mode, full_context, false, window, cx)
            });
            self.detached_diff.scratch_view = Some(view.clone());
            self.detached_diff.scratch_web_tab_open = true;
            view
        };
        div().size_full().child(view).into_any_element()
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
