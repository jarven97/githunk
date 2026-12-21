mod close_guard;
mod export_preview;
mod helpers;
mod hub_fetch;
mod lifecycle;
mod open_repo;
mod tool_tabs;
mod workspace_nav_and_apps;
mod workspace_ops;
pub use close_guard::{CloseGuardFindings, CloseTarget};
pub use export_preview::*;
pub use helpers::*;
#[cfg(test)]
mod tests;

use super::*;
use githunk_core::workspace as workspaces;

/// Independent GPUI entity holding read-only snapshots queried by `ActivityView`.
/// Kept separate from `AppShell` so `ActivityHost` read callbacks never borrow
/// `AppShell` while it holds an active `update` lease.
#[derive(Clone)]
pub struct ActivityHostState {
    pub services: githunk_backend::AppServices,
    pub(super) review_store: Option<std::rc::Rc<dyn githunk_plugin_review_api::AsyncReviewStore>>,
    pub(super) plugin_settings: std::rc::Rc<crate::plugin::PluginSettingsStore>,
    pub(super) enabled_nav_dimensions: Vec<githunk_activity::ActivityDimension>,
    pub host: Arc<dyn githunk_platform::AppHost>,
    pub open_repo_tabs: Vec<(String, githunk_core::RepoOrigin, PathBuf)>,
    pub workspaces: workspaces::WorkspaceStore,
}

impl ActivityHostState {
    pub fn repo_sources(&self) -> githunk_activity::ActivityRepoSnapshotInput {
        let default_origin = self.services.router.default_origin();
        githunk_activity::ActivityRepoSnapshotInput {
            open_paths: self
                .open_repo_tabs
                .iter()
                .filter(|(_, origin, _)| *origin == default_origin)
                .map(|(_, _, path)| path.clone())
                .collect(),
            recent_paths: self
                .workspaces
                .repositories()
                .iter()
                .filter(|entry| entry.origin == default_origin)
                .map(|entry| entry.path.clone())
                .collect(),
        }
    }

    pub fn activity_backend(&self) -> std::sync::Arc<dyn githunk_backend::ActivityBackend> {
        std::sync::Arc::new(githunk_backend::NoopActivityBackend)
    }

    pub fn ledger_store(
        &self,
    ) -> Option<std::sync::Arc<dyn githunk_plugin_review_api::ReviewLedgerStore>> {
        None
    }

    pub fn resolve_repo_id_for_path(&self, path: &Path) -> Option<String> {
        self.workspaces
            .repo_id_for_path_with(path, |p| self.host.normalize_path(p))
            .map(str::to_owned)
    }

    pub(crate) fn resolve_review_root_path(&self, repo_id: &str) -> Option<PathBuf> {
        self.workspaces.repo_path(repo_id).cloned().or_else(|| {
            self.open_repo_tabs
                .iter()
                .find_map(|(session_id, _, path)| (session_id == repo_id).then(|| path.clone()))
        })
    }

    pub(crate) fn resolve_review_origin(&self, repo_id: &str) -> githunk_core::RepoOrigin {
        if let Some(entry) = self.workspaces.repo_entry(repo_id) {
            return entry.origin.clone();
        }
        if let Some((_, origin, _)) = self
            .open_repo_tabs
            .iter()
            .find(|(session_id, _, _)| session_id == repo_id)
        {
            return origin.clone();
        }
        self.services.router.default_origin()
    }

    pub(crate) fn display_name_for_root_path(&self, path: &Path) -> String {
        self.workspaces
            .display_name_for_path_with(path, |p| self.host.normalize_path(p))
            .map(str::to_owned)
            .unwrap_or_else(|| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string())
            })
    }

    pub fn resolve_review_repo_display_name(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
    ) -> String {
        let root_name = self
            .resolve_review_root_path(repo_id)
            .map(|path| self.display_name_for_root_path(&path))
            .unwrap_or_else(|| repo_id.to_owned());
        export_preview::format_repo_breadcrumb(&root_name, submodule_path)
    }

    pub(crate) fn resolve_review_work_dir(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
    ) -> Option<PathBuf> {
        let root = self.resolve_review_root_path(repo_id)?;
        export_preview::join_safe_submodule_dir(&root, submodule_path)
    }

    pub fn format_review_record_markdown(
        &self,
        record: &githunk_plugin_review_api::ReviewRecord,
    ) -> (String, String, String) {
        let display_name = self
            .resolve_review_repo_display_name(&record.repo_id, record.submodule_path.as_deref());
        let excerpts = HashMap::new();
        let options = githunk_plugin_review_api::markdown_export_options_from_settings(
            &self
                .plugin_settings
                .read_view(githunk_plugin_review_api::REVIEW_PLUGIN_ID),
            &i18n::current(),
        );
        let markdown = githunk_plugin_review_api::format_review_markdown_with_options(
            record,
            &display_name,
            &excerpts,
            &options,
        );
        let filename =
            githunk_plugin_review_api::suggested_review_markdown_filename(record, &display_name);
        (display_name, filename, markdown)
    }

    pub fn format_review_record_markdown_async(
        &self,
        record: githunk_plugin_review_api::ReviewRecord,
    ) -> githunk_backend::BoxFuture<'static, (String, String, String)> {
        let display_name = self
            .resolve_review_repo_display_name(&record.repo_id, record.submodule_path.as_deref());
        let resolved_work_dir =
            self.resolve_review_work_dir(&record.repo_id, record.submodule_path.as_deref());
        let origin = self.resolve_review_origin(&record.repo_id);
        let bundle = self.services.router.resolve(&origin);
        let options = githunk_plugin_review_api::markdown_export_options_from_settings(
            &self
                .plugin_settings
                .read_view(githunk_plugin_review_api::REVIEW_PLUGIN_ID),
            &i18n::current(),
        );
        Box::pin(async move {
            let excerpts = match bundle {
                Some(bundle) => {
                    export_preview::extract_review_excerpts_async(
                        &bundle,
                        resolved_work_dir.as_deref(),
                        &record.target,
                        &record.comments,
                    )
                    .await
                }
                None => HashMap::new(),
            };
            let markdown = githunk_plugin_review_api::format_review_markdown_with_options(
                &record,
                &display_name,
                &excerpts,
                &options,
            );
            let filename = githunk_plugin_review_api::suggested_review_markdown_filename(
                &record,
                &display_name,
            );
            (display_name, filename, markdown)
        })
    }
}

impl AppShell {
    pub fn active_app_tab(&self) -> Option<&AppTab> {
        self.tab_state
            .active_tab
            .and_then(|index| self.tab_state.tabs.get(index))
    }

    pub fn active_tab(&self) -> Option<Entity<RepoTab>> {
        self.active_app_tab().and_then(|tab| tab.repository.clone())
    }

    pub fn capabilities_for_origin(
        &self,
        origin: &githunk_core::RepoOrigin,
    ) -> githunk_backend::GitBackendCapabilities {
        if let Some(bundle) = self.bundle_for_origin(origin) {
            bundle.capabilities
        } else if origin.is_local() {
            githunk_backend::GitBackendCapabilities::local_full()
        } else {
            githunk_backend::GitBackendCapabilities::remote_basic(true)
        }
    }

    pub fn active_tab_capabilities(
        &self,
        cx: &App,
    ) -> Option<githunk_backend::GitBackendCapabilities> {
        self.active_tab()
            .map(|tab| self.capabilities_for_origin(&tab.read(cx).origin))
    }

    pub fn repository_tabs(&self) -> impl Iterator<Item = Entity<RepoTab>> + '_ {
        self.tab_state
            .tabs
            .iter()
            .filter_map(|tab| tab.repository.clone())
    }

    pub fn repository_tab(&self, id: u64, cx: &App) -> Option<Entity<RepoTab>> {
        self.repository_tabs().find(|tab| tab.read(cx).id == id)
    }

    pub fn app_tab_index(&self, id: AppTabId) -> Option<usize> {
        self.tab_state.tabs.iter().position(|tab| tab.id == id)
    }

    pub fn move_app_tab(&mut self, dragged: AppTabId, target: AppTabId, cx: &mut Context<Self>) {
        let (Some(from), Some(to)) = (self.app_tab_index(dragged), self.app_tab_index(target))
        else {
            return;
        };
        self.move_app_tab_indices(from, to, cx);
    }

    pub fn drop_app_tab(&mut self, dragged: AppTabId, target: AppTabId, cx: &mut Context<Self>) {
        self.tab_state.tab_drag_cursor_x = None;
        self.tab_state.tab_drag_auto_scroll_task = None;
        let indicator = self.tab_state.tab_drag_indicator.take();
        if let Some((indicator_target, side)) = indicator
            && indicator_target == target
        {
            self.move_app_tab_with_side(dragged, target, side, cx);
        } else {
            self.move_app_tab(dragged, target, cx);
        }
    }

    pub fn drop_app_tab_at_indicator(&mut self, dragged: AppTabId, cx: &mut Context<Self>) {
        self.tab_state.tab_drag_cursor_x = None;
        self.tab_state.tab_drag_auto_scroll_task = None;
        if let Some((target, side)) = self.tab_state.tab_drag_indicator.take() {
            self.move_app_tab_with_side(dragged, target, side, cx);
        }
    }

    pub fn update_app_tab_drag_auto_scroll(
        &mut self,
        cursor: gpui_kit::Point<gpui_kit::Pixels>,
        viewport_bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let within_y = cursor.y >= viewport_bounds.top() - gpui_kit::px(24.0)
            && cursor.y <= viewport_bounds.bottom() + gpui_kit::px(24.0);
        if !within_y {
            self.tab_state.tab_drag_cursor_x = None;
            self.tab_state.tab_drag_auto_scroll_task = None;
            return;
        }
        self.tab_state.tab_drag_cursor_x = Some(f32::from(cursor.x));
        if auto_scroll_horizontal_tab_bar(&self.tab_state.tab_bar_scroll, cursor.x) {
            cx.notify();
            if self.tab_state.tab_drag_auto_scroll_task.is_none() {
                let task = cx.spawn(async move |app, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                        let keep_going = app
                            .update(cx, |app, cx| {
                                if !cx.has_active_drag() {
                                    app.tab_state.tab_drag_cursor_x = None;
                                    app.tab_state.tab_drag_auto_scroll_task = None;
                                    return false;
                                }
                                let Some(cursor_x) = app.tab_state.tab_drag_cursor_x else {
                                    app.tab_state.tab_drag_auto_scroll_task = None;
                                    return false;
                                };
                                if auto_scroll_horizontal_tab_bar(
                                    &app.tab_state.tab_bar_scroll,
                                    gpui_kit::px(cursor_x),
                                ) {
                                    cx.notify();
                                    true
                                } else {
                                    app.tab_state.tab_drag_auto_scroll_task = None;
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !keep_going {
                            break;
                        }
                    }
                });
                self.tab_state.tab_drag_auto_scroll_task = Some(task);
            }
        } else {
            self.tab_state.tab_drag_auto_scroll_task = None;
        }
    }

    pub fn move_app_tab_with_side(
        &mut self,
        dragged: AppTabId,
        target: AppTabId,
        side: DragInsertSide,
        cx: &mut Context<Self>,
    ) {
        self.tab_state.tab_drag_indicator = None;
        self.tab_state.tab_drag_cursor_x = None;
        self.tab_state.tab_drag_auto_scroll_task = None;
        let (Some(from), Some(target_idx)) =
            (self.app_tab_index(dragged), self.app_tab_index(target))
        else {
            return;
        };
        if from == target_idx {
            cx.notify();
            return;
        }
        let desired_slot = match side {
            DragInsertSide::Before => target_idx,
            DragInsertSide::After => target_idx + 1,
        };
        let to = if from < desired_slot {
            desired_slot - 1
        } else {
            desired_slot
        };
        self.move_app_tab_indices(from, to, cx);
    }

    pub(crate) fn move_app_tab_indices(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.tab_state.tabs.len() || to >= self.tab_state.tabs.len() {
            cx.notify();
            return;
        }
        let tab = self.tab_state.tabs.remove(from);
        self.tab_state.tabs.insert(to, tab);
        self.tab_state.active_tab = self.tab_state.active_tab.map(|active| {
            if active == from {
                to
            } else if from < to && active > from && active <= to {
                active - 1
            } else if from > to && active >= to && active < from {
                active + 1
            } else {
                active
            }
        });
        if let Some(active) = self.tab_state.active_tab {
            self.tab_state.pending_tab_bar_scroll = self.tab_state.tabs.get(active).map(|t| t.id);
        }
        self.sync_recent_repositories(cx);
        self.sync_remote_connection_badge(cx);
        cx.notify();
    }

    pub fn close_other_tabs(&mut self, keep: AppTabId, cx: &mut Context<Self>) {
        let Some(keep_index) = self.app_tab_index(keep) else {
            return;
        };
        if self.tab_state.active_tab != Some(keep_index) {
            self.activate_app_tab(keep_index, cx);
        }
        let indices: Vec<usize> = (0..self.tab_state.tabs.len())
            .filter(|&i| self.tab_state.tabs[i].id != keep)
            .rev()
            .collect();
        for index in indices {
            self.close_tab(index, cx);
        }
    }

    pub fn close_tabs_to_right(&mut self, anchor: AppTabId, cx: &mut Context<Self>) {
        let Some(anchor_index) = self.app_tab_index(anchor) else {
            return;
        };
        if self
            .tab_state
            .active_tab
            .is_some_and(|active| active > anchor_index)
        {
            self.activate_app_tab(anchor_index, cx);
        }
        for index in (anchor_index + 1..self.tab_state.tabs.len()).rev() {
            self.close_tab(index, cx);
        }
    }

    pub fn close_tabs_to_left(&mut self, anchor: AppTabId, cx: &mut Context<Self>) {
        let Some(anchor_index) = self.app_tab_index(anchor) else {
            return;
        };
        if self
            .tab_state
            .active_tab
            .is_some_and(|active| active < anchor_index)
        {
            self.activate_app_tab(anchor_index, cx);
        }
        for index in (0..anchor_index).rev() {
            self.close_tab(index, cx);
        }
    }

    pub fn close_all_tabs(&mut self, cx: &mut Context<Self>) {
        if self.tab_state.tabs.is_empty() {
            return;
        }
        self.tab_state.active_tab = None;
        for index in (0..self.tab_state.tabs.len()).rev() {
            self.close_tab(index, cx);
        }
        self.show_initial_hub(cx);
    }

    pub fn update_tab(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut RepoTab, &mut Context<RepoTab>),
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.repository_tab(id, cx) {
            tab.update(cx, update);
        }
    }
}
