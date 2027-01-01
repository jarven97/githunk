mod commit_picker;
mod compare_bar;
mod compare_select;
mod local_search;
mod model;
mod repo_shell;
mod scratch_actions;
mod scratch_render;
mod scratch_window;
#[cfg(test)]
mod tests;

pub use model::*;
pub use repo_shell::{DetachedDiffHostContext, DetachedDiffInit, SharedParentServices};
pub use scratch_window::ScratchCompareWindowView;

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::TitleBar;

use super::*;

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
    bounds: Bounds<Pixels>,
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))] zoom: f32,
) -> WindowOptions {
    let mut options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(
            px(DETACHED_WINDOW_MIN_WIDTH),
            px(DETACHED_WINDOW_MIN_HEIGHT),
        )),
        window_decorations: Some(WindowDecorations::Client),
        ..TitleBar::window_options()
    };
    if let Some(titlebar) = &mut options.titlebar {
        // Keep `titlebar.title = None` (matching the main window) so macOS
        // hides the native title bar before any `setTitle:` call repositions
        // traffic lights; the window title is applied inside `open_window`.
        titlebar.title = None;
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
        let initial_title = t!("compare.window_title").to_string();
        let options = detached_window_options(bounds, zoom);

        let app_weak = cx.weak_entity();
        let diff_mode = self.file_tree_diff.diff_mode;
        let full_context = self.file_tree_diff.diff_full_context;
        let captured: Rc<RefCell<Option<Entity<ScratchCompareWindowView>>>> =
            Rc::new(RefCell::new(None));
        let captured_for_build = Rc::clone(&captured);

        let open_task = cx.open_window(options, move |win, cx| {
            let zoom = current_ui_zoom(cx);
            win.set_rem_size(BASE_REM_SIZE * zoom);
            #[cfg(target_os = "macos")]
            win.set_traffic_light_position(githunk_ui::ui::titlebar::macos_traffic_light_position(
                zoom,
            ));
            win.set_window_title(&initial_title);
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
    /// isolated Repository Diff window backed by a detached [`AppShell`]
    /// (1:1 feature parity with the main window's Diff view) and restores the
    /// main window to `CenterView::Graph`.
    pub fn pop_out_active_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if !self.host.capabilities().is_desktop {
            return;
        }
        self.detached_diff.prune_dead_repo_windows(cx);

        // Clone the tab BEFORE calling `self.show_graph(cx)` so the detached
        // window starts with the exact Diff/FilePreview target and loaded diff.
        let tab_snapshot = tab.read(cx).clone();
        let tab_id = tab_snapshot.id;
        let repo_name = tab_snapshot
            .active_worktree
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| tab_snapshot.active_worktree.display().to_string());
        let active_path = tab_snapshot
            .active_diff_target()
            .map(|t| t.path().to_path_buf());
        let window_id = self.detached_diff.allocate_repo_window_id();
        let cascade_index = self.detached_diff.repo_windows.len();

        let shared_services = SharedParentServices {
            diff_renderer_registry: self
                .plugins
                .services()
                .get::<githunk_plugin_api::DiffRendererRegistryServiceKey>(),
            mailmap_preference: self
                .plugins
                .services()
                .get::<githunk_shell_services::MailmapPreferenceKey>(),
            author_identity: self
                .plugins
                .services()
                .get::<githunk_plugin_api::AuthorIdentityServiceKey>(),
        };

        let initial_diff_files = (!self.file_tree_diff.diff_multi_file)
            .then(|| self.peek_active_diff_state(cx))
            .flatten()
            .map(|state| state.read(cx).files().to_vec())
            .filter(|files| !files.is_empty());

        let init = DetachedDiffInit {
            window_id,
            source_tab_id: tab_id,
            repo_name: repo_name.clone(),
            parent: cx.weak_entity(),
            tab_snapshot,
            initial_diff_files,
            settings: self.settings_form.settings.clone(),
            keymap: self.settings_form.keymap.clone(),
            workspaces: self.tab_state.workspaces.clone(),
            services: self.services.clone(),
            host: Arc::clone(&self.host),
            diff_mode: self.file_tree_diff.diff_mode,
            diff_split_ratio: self.file_tree_diff.diff_split_ratio,
            diff_full_context: self.file_tree_diff.diff_full_context,
            diff_inline_mode: self.file_tree_diff.diff_inline_mode,
            diff_multi_file: self.file_tree_diff.diff_multi_file,
            diff_markdown_preview: self.file_tree_diff.diff_markdown_preview,
            file_tree_view: self.file_tree_diff.file_tree_view,
            commit_file_tree_view: self.file_tree_diff.commit_file_tree_view,
            expanded_tree_items: self.file_tree_diff.expanded_tree_items.clone(),
            shared_services,
            is_native_window: true,
        };

        // Restore Commit Graph in the main window immediately so the user can
        // browse history/files freely while this detached window stays isolated.
        self.show_graph(cx);

        let visible = window
            .display(cx)
            .or_else(|| cx.primary_display())
            .map(|d| d.visible_bounds());
        let bounds = resolve_detached_window_bounds(visible, cascade_index);
        let zoom = current_ui_zoom(cx);
        let title = active_path
            .as_ref()
            .map(|p| format!("{} — {}", p.display(), repo_name))
            .unwrap_or_else(|| format!("{} — {}", repo_name, t!("compare.window_title_diff")));
        let options = detached_window_options(bounds, zoom);

        let app_weak = cx.weak_entity();
        let captured: Rc<RefCell<Option<Entity<AppShell>>>> = Rc::new(RefCell::new(None));
        let captured_for_build = Rc::clone(&captured);

        let open_task = cx.open_window(options, move |win, cx| {
            let zoom = current_ui_zoom(cx);
            win.set_rem_size(BASE_REM_SIZE * zoom);
            #[cfg(target_os = "macos")]
            win.set_traffic_light_position(githunk_ui::ui::titlebar::macos_traffic_light_position(
                zoom,
            ));
            win.set_window_title(&title);
            let app_on_close = app_weak.clone();
            win.on_window_should_close(cx, move |_, cx| {
                app_on_close
                    .update(cx, |app, cx| app.handle_repo_window_closed(window_id, cx))
                    .ok();
                true
            });
            let view = cx.new(|cx| AppShell::new_detached_diff(init, win, cx));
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
                        app.diff_host.set_active_detached_window(Some(window_id));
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
        self.diff_host.clear_active_detached_window_if(window_id);
        let Some(slot) = self.detached_diff.remove_repo_window(window_id) else {
            return;
        };
        let (restore_target, restore_staged) = slot
            .view
            .read(cx)
            .active_tab()
            .map(|detached_tab| {
                let t = detached_tab.read(cx);
                let target = t.active_diff_target();
                let staged = t.selected_change().is_some_and(|c| c.is_staged());
                (target, staged)
            })
            .unwrap_or((None, false));
        let handle = slot.handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        });
        if let Some(index) = self.app_tab_index(AppTabId::Repository(slot.tab_id)) {
            self.activate_app_tab(index, cx);
        }
        if let Some(tab) = self.repository_tab(slot.tab_id, cx) {
            match restore_target {
                Some(ActiveDiff::WorkingTree { path }) => {
                    tab.update(cx, |tab, cx| {
                        tab.clear_commit_selection();
                        if restore_staged {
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
                Some(ActiveDiff::Commit { oid, path }) => {
                    tab.update(cx, |tab, cx| {
                        if tab.selected_commit() != Some(oid) || tab.comparison_target().is_some() {
                            tab.select_commit_single(oid);
                        }
                        if tab.commit_files(oid).is_some() {
                            tab.select_commit_path(path);
                        } else {
                            tab.select_commit_path_unchecked(oid, path);
                        }
                        tab.error = None;
                        cx.notify();
                    });
                    self.load_commit_files(tab.clone(), oid, cx);
                    self.sync_commit_file_tree(cx);
                    self.load_commit_diff(tab, cx);
                }
                Some(ActiveDiff::Comparison { comparison, path }) => {
                    tab.update(cx, |tab, cx| {
                        if tab.comparison_target() != Some(comparison) {
                            match comparison {
                                Comparison::Commits(pair) => {
                                    tab.compare_commit_pair(pair.base, pair.target);
                                }
                                Comparison::WorkingTree { oid } => {
                                    tab.compare_commit_with_working_tree(oid);
                                }
                            }
                        }
                        if tab.comparison_files(comparison).is_some() {
                            tab.select_comparison_path(path);
                        }
                        tab.error = None;
                        cx.notify();
                    });
                    self.load_comparison_files(tab.clone(), comparison, cx);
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
        self.diff_host.clear_active_detached_window_if(window_id);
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
        let diff_host = Rc::clone(&self.diff_host);
        self.detached_diff.repo_windows.retain(|slot| {
            if slot.tab_id == tab_id {
                diff_host.clear_active_detached_window_if(slot.id);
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
