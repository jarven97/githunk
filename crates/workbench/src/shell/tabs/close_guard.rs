use std::collections::HashSet;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{App, Context, Entity, Styled as _, WeakEntity, Window};

use crate::shell::{AppShell, AppTabId, RepoTab};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloseGuardFindings {
    pub blockers: Vec<crate::plugin::CloseBlocker>,
}

impl CloseGuardFindings {
    pub fn has_blockers(&self) -> bool {
        !self.blockers.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseTarget {
    SingleTab(usize),
    OtherTabs(AppTabId),
    TabsToRight(AppTabId),
    TabsToLeft(AppTabId),
    AllTabs,
    BottomPanel,
    CloseWindow,
    QuitApp,
}

impl AppShell {
    pub(crate) fn repo_id_for_tab(&self, tab: &Entity<RepoTab>, cx: &App) -> String {
        let tab_ref = tab.read(cx);
        let root_path = Self::persisted_tab_path(tab_ref);
        self.tab_state
            .workspaces
            .repo_id_for_origin_and_path_with(&tab_ref.origin, &root_path, |p| {
                if tab_ref.origin.is_local() {
                    self.host.normalize_path(p)
                } else {
                    githunk_platform::normalize_lexical_path(p)
                }
            })
            .map(str::to_owned)
            .unwrap_or_else(|| tab_ref.session_id.clone())
    }

    fn closing_indices_for_target(&self, target: CloseTarget) -> Vec<usize> {
        match target {
            CloseTarget::SingleTab(index) => {
                if index < self.tab_state.tabs.len() {
                    vec![index]
                } else {
                    Vec::new()
                }
            }
            CloseTarget::OtherTabs(keep) => {
                if self.app_tab_index(keep).is_none() {
                    return Vec::new();
                }
                (0..self.tab_state.tabs.len())
                    .filter(|&i| {
                        let id = self.tab_state.tabs[i].id;
                        id != keep && !self.is_pinned_non_scrollable_tab(id)
                    })
                    .collect()
            }
            CloseTarget::TabsToRight(anchor) => {
                let Some(anchor_idx) = self.app_tab_index(anchor) else {
                    return Vec::new();
                };
                (anchor_idx + 1..self.tab_state.tabs.len())
                    .filter(|&i| !self.is_pinned_non_scrollable_tab(self.tab_state.tabs[i].id))
                    .collect()
            }
            CloseTarget::TabsToLeft(anchor) => {
                let Some(anchor_idx) = self.app_tab_index(anchor) else {
                    return Vec::new();
                };
                (0..anchor_idx)
                    .filter(|&i| !self.is_pinned_non_scrollable_tab(self.tab_state.tabs[i].id))
                    .collect()
            }
            CloseTarget::AllTabs | CloseTarget::CloseWindow | CloseTarget::QuitApp => {
                (0..self.tab_state.tabs.len()).collect()
            }
            CloseTarget::BottomPanel => Vec::new(),
        }
    }

    fn collect_tab_ids_and_repo_ids(
        &self,
        closing_indices: &[usize],
        cx: &App,
    ) -> (HashSet<u64>, HashSet<String>, HashSet<String>) {
        let closing_set: HashSet<usize> = closing_indices.iter().copied().collect();
        let mut closing_tab_ids = HashSet::new();
        let mut closing_repo_ids = HashSet::new();
        let mut remaining_repo_ids = HashSet::new();

        for (idx, tab) in self.tab_state.tabs.iter().enumerate() {
            let Some(repo) = tab.repository.as_ref() else {
                continue;
            };
            let repo_id = self.repo_id_for_tab(repo, cx);
            if closing_set.contains(&idx) {
                closing_tab_ids.insert(repo.read(cx).id);
                closing_repo_ids.insert(repo_id);
            } else {
                remaining_repo_ids.insert(repo_id);
            }
        }
        (closing_tab_ids, closing_repo_ids, remaining_repo_ids)
    }

    fn close_guard_scope_for_tabs(
        &self,
        closing_indices: &[usize],
        closing_all: bool,
        cx: &App,
    ) -> crate::plugin::CloseGuardScope {
        let (closing_tab_ids, closing_repo_ids, remaining_repo_ids) =
            self.collect_tab_ids_and_repo_ids(closing_indices, cx);
        let exclusive_closing: Vec<String> = closing_repo_ids
            .into_iter()
            .filter(|id| !remaining_repo_ids.contains(id))
            .collect();
        let closing_active_tab = closing_all
            || self
                .tab_state
                .active_tab
                .is_some_and(|active| closing_indices.contains(&active));
        crate::plugin::CloseGuardScope {
            closing_all,
            closing_tab_ids: closing_tab_ids.into_iter().collect(),
            closing_repo_ids: exclusive_closing,
            closing_active_tab,
            closing_bottom_panel_has_repo: None,
        }
    }

    fn close_guard_scope_for_target(
        &self,
        target: CloseTarget,
        cx: &App,
    ) -> crate::plugin::CloseGuardScope {
        if matches!(target, CloseTarget::BottomPanel) {
            return crate::plugin::CloseGuardScope {
                closing_bottom_panel_has_repo: Some(self.active_tab().is_some()),
                ..Default::default()
            };
        }
        let closing_indices = self.closing_indices_for_target(target);
        let is_app_wide = matches!(
            target,
            CloseTarget::AllTabs | CloseTarget::CloseWindow | CloseTarget::QuitApp
        );
        self.close_guard_scope_for_tabs(&closing_indices, is_app_wide, cx)
    }

    fn file_preview_close_blockers_for_scope(
        &self,
        scope: &crate::plugin::CloseGuardScope,
    ) -> Vec<crate::plugin::CloseBlocker> {
        if scope.closing_bottom_panel_has_repo.is_some()
            || !self.file_tree_diff.file_preview_editing
            || !self.file_tree_diff.file_preview_dirty
        {
            return Vec::new();
        }
        let affects_editor = scope.closing_all
            || self
                .file_tree_diff
                .file_preview_editor_key
                .as_ref()
                .map_or(scope.closing_active_tab, |(tab_id, ..)| {
                    scope.closing_tab_ids.contains(tab_id)
                });
        if !affects_editor {
            return Vec::new();
        }
        let file_label = self
            .file_tree_diff
            .file_preview_editor_key
            .as_ref()
            .and_then(|(_, _, path, _, _)| path.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("file preview");
        vec![crate::plugin::CloseBlocker {
            source_id: "file-preview-editor".to_owned(),
            message: format!("Unsaved changes in {file_label}"),
        }]
    }

    fn plugin_close_blockers_for_scope(
        &self,
        scope: &crate::plugin::CloseGuardScope,
        cx: &App,
    ) -> Vec<crate::plugin::CloseBlocker> {
        let mut blockers = self.file_preview_close_blockers_for_scope(scope);
        let _diff_host_lease = self.lease_diff_host(cx);
        if let Some(guards) = self
            .plugins
            .services()
            .get::<crate::plugin::CloseGuardServiceKey>()
        {
            blockers.extend(guards.check(scope, cx));
        }
        blockers
    }

    fn prepare_close_guard_for_scope(
        &self,
        scope: &crate::plugin::CloseGuardScope,
        cx: &App,
    ) -> (
        Vec<crate::plugin::CloseBlocker>,
        Vec<crate::plugin::CloseGuardBackgroundTask>,
    ) {
        let mut sync_blockers = self.file_preview_close_blockers_for_scope(scope);
        let _diff_host_lease = self.lease_diff_host(cx);
        let (plugin_blockers, async_tasks) = self
            .plugins
            .services()
            .get::<crate::plugin::CloseGuardServiceKey>()
            .map(|guards| guards.check_or_prepare_async(scope, cx))
            .unwrap_or_default();
        sync_blockers.extend(plugin_blockers);
        (sync_blockers, async_tasks)
    }

    pub fn plugin_close_blockers_for_tabs(
        &self,
        closing_indices: &[usize],
        closing_all: bool,
        cx: &App,
    ) -> Vec<crate::plugin::CloseBlocker> {
        let scope = self.close_guard_scope_for_tabs(closing_indices, closing_all, cx);
        self.plugin_close_blockers_for_scope(&scope, cx)
    }

    fn prepare_close_guard_for_tabs(
        &self,
        closing_indices: &[usize],
        closing_all: bool,
        cx: &App,
    ) -> (
        Vec<crate::plugin::CloseBlocker>,
        Vec<crate::plugin::CloseGuardBackgroundTask>,
    ) {
        let scope = self.close_guard_scope_for_tabs(closing_indices, closing_all, cx);
        self.prepare_close_guard_for_scope(&scope, cx)
    }

    pub fn inspect_close_guard_for_tabs(
        &self,
        closing_indices: &[usize],
        include_fallback: bool,
        cx: &App,
    ) -> CloseGuardFindings {
        let blockers = self.plugin_close_blockers_for_tabs(closing_indices, include_fallback, cx);
        CloseGuardFindings { blockers }
    }

    pub fn inspect_close_guard_for_app(&self, cx: &App) -> CloseGuardFindings {
        let all_indices: Vec<usize> = (0..self.tab_state.tabs.len()).collect();
        self.inspect_close_guard_for_tabs(&all_indices, true, cx)
    }

    pub fn inspect_close_guard_for_bottom_panel(&self, cx: &App) -> CloseGuardFindings {
        let scope = self.close_guard_scope_for_target(CloseTarget::BottomPanel, cx);
        CloseGuardFindings {
            blockers: self.plugin_close_blockers_for_scope(&scope, cx),
        }
    }

    pub fn request_close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.request_close_target(CloseTarget::SingleTab(index), window, cx);
    }

    pub fn request_close_other_tabs(
        &mut self,
        keep: AppTabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_close_target(CloseTarget::OtherTabs(keep), window, cx);
    }

    pub fn request_close_tabs_to_right(
        &mut self,
        anchor: AppTabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_close_target(CloseTarget::TabsToRight(anchor), window, cx);
    }

    pub fn request_close_tabs_to_left(
        &mut self,
        anchor: AppTabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_close_target(CloseTarget::TabsToLeft(anchor), window, cx);
    }

    pub fn request_close_all_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_close_target(CloseTarget::AllTabs, window, cx);
    }

    pub fn request_quit_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_pending_settings_save();
        self.request_close_target(CloseTarget::QuitApp, window, cx);
    }

    /// Invoked by `window.on_window_should_close`. Returns `true` to allow the
    /// window to close immediately, or `false` to intercept and prompt the user
    /// when running terminals or unsaved review comments exist.
    pub fn handle_window_should_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.flush_pending_settings_save();
        if self.tab_state.close_window_confirmed {
            return true;
        }
        if self.tab_state.close_guard_in_flight {
            return false;
        }

        if cfg!(any(test, feature = "test-support")) {
            let findings = self.inspect_close_guard_for_app(cx);
            if !findings.has_blockers() {
                return true;
            }
            self.tab_state.close_guard_in_flight = true;
            Self::open_close_guard_dialog(
                cx.weak_entity(),
                CloseTarget::CloseWindow,
                findings,
                window,
                cx,
            );
            return false;
        }

        let all_indices: Vec<usize> = (0..self.tab_state.tabs.len()).collect();
        let (sync_blockers, async_tasks) =
            self.prepare_close_guard_for_tabs(&all_indices, true, cx);

        if async_tasks.is_empty() {
            let findings = CloseGuardFindings {
                blockers: sync_blockers,
            };
            if !findings.has_blockers() {
                return true;
            }
            self.tab_state.close_guard_in_flight = true;
            Self::open_close_guard_dialog(
                cx.weak_entity(),
                CloseTarget::CloseWindow,
                findings,
                window,
                cx,
            );
            return false;
        }

        self.spawn_async_close_guard_check(
            CloseTarget::CloseWindow,
            sync_blockers,
            async_tasks,
            window,
            cx,
        );
        false
    }

    pub(crate) fn request_close_target(
        &mut self,
        target: CloseTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_state.close_guard_in_flight {
            return;
        }
        let closing_indices = self.closing_indices_for_target(target);
        let allows_empty_tabs = matches!(
            target,
            CloseTarget::AllTabs
                | CloseTarget::BottomPanel
                | CloseTarget::CloseWindow
                | CloseTarget::QuitApp
        );
        if closing_indices.is_empty() && !allows_empty_tabs {
            return;
        }
        let scope = self.close_guard_scope_for_target(target, cx);

        if cfg!(any(test, feature = "test-support")) {
            let findings = CloseGuardFindings {
                blockers: self.plugin_close_blockers_for_scope(&scope, cx),
            };
            if !findings.has_blockers() {
                self.execute_close_target(target, window, cx);
            } else {
                self.tab_state.close_guard_in_flight = true;
                Self::open_close_guard_dialog(cx.weak_entity(), target, findings, window, cx);
            }
            return;
        }

        let (sync_blockers, async_tasks) = self.prepare_close_guard_for_scope(&scope, cx);

        if async_tasks.is_empty() {
            let findings = CloseGuardFindings {
                blockers: sync_blockers,
            };
            if !findings.has_blockers() {
                self.execute_close_target(target, window, cx);
            } else {
                self.tab_state.close_guard_in_flight = true;
                Self::open_close_guard_dialog(cx.weak_entity(), target, findings, window, cx);
            }
            return;
        }

        self.spawn_async_close_guard_check(target, sync_blockers, async_tasks, window, cx);
    }

    fn spawn_async_close_guard_check(
        &mut self,
        target: CloseTarget,
        mut blockers: Vec<crate::plugin::CloseBlocker>,
        async_tasks: Vec<crate::plugin::CloseGuardBackgroundTask>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tab_state.close_guard_in_flight = true;
        let window_handle = window.window_handle();
        let app_weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let async_blockers = cx
                .background_executor()
                .spawn(async move {
                    let mut results = Vec::new();
                    for task in async_tasks {
                        results.extend(task());
                    }
                    results
                })
                .await;
            blockers.extend(async_blockers);
            let findings = CloseGuardFindings { blockers };
            let _ = window_handle.update(cx, |_, window, cx| {
                if !findings.has_blockers() {
                    let _ = app_weak.update(cx, |app, cx| {
                        app.tab_state.close_guard_in_flight = false;
                        app.execute_close_target(target, window, cx);
                    });
                } else {
                    Self::open_close_guard_dialog(app_weak.clone(), target, findings, window, cx);
                }
            });
        })
        .detach();
    }

    fn notify_close_guards_discarded(
        &mut self,
        closing_indices: &[usize],
        discard_all: bool,
        cx: &mut App,
    ) {
        let scope = self.close_guard_scope_for_tabs(closing_indices, discard_all, cx);
        if !self
            .file_preview_close_blockers_for_scope(&scope)
            .is_empty()
        {
            self.reset_file_preview_edit_state();
        }
        let _diff_host_lease = self.lease_diff_host(cx);
        if let Some(guards) = self
            .plugins
            .services()
            .get::<crate::plugin::CloseGuardServiceKey>()
        {
            guards.notify_discarded(&scope, cx);
        }
    }

    fn execute_close_target(
        &mut self,
        target: CloseTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tab_state.close_guard_in_flight = false;
        let closing_indices = self.closing_indices_for_target(target);
        match target {
            CloseTarget::SingleTab(index) => {
                self.notify_close_guards_discarded(&closing_indices, false, cx);
                self.close_tab(index, cx);
            }
            CloseTarget::OtherTabs(keep) => {
                self.notify_close_guards_discarded(&closing_indices, false, cx);
                self.close_other_tabs(keep, cx);
            }
            CloseTarget::TabsToRight(anchor) => {
                self.notify_close_guards_discarded(&closing_indices, false, cx);
                self.close_tabs_to_right(anchor, cx);
            }
            CloseTarget::TabsToLeft(anchor) => {
                self.notify_close_guards_discarded(&closing_indices, false, cx);
                self.close_tabs_to_left(anchor, cx);
            }
            CloseTarget::AllTabs => {
                self.notify_close_guards_discarded(&closing_indices, true, cx);
                self.close_all_tabs(cx);
            }
            CloseTarget::BottomPanel => {
                self.force_close_log_panel(window, cx);
            }
            CloseTarget::CloseWindow => {
                self.tab_state.close_window_confirmed = true;
                window.remove_window();
            }
            CloseTarget::QuitApp => {
                self.tab_state.close_window_confirmed = true;
                cx.quit();
            }
        }
    }

    fn open_close_guard_dialog(
        app_weak: WeakEntity<Self>,
        target: CloseTarget,
        findings: CloseGuardFindings,
        window: &mut Window,
        cx: &mut App,
    ) {
        let is_zh = githunk_ui::i18n::current()
            .to_ascii_lowercase()
            .starts_with("zh");
        let is_quit = matches!(target, CloseTarget::QuitApp);

        let title = match (target, is_zh) {
            (CloseTarget::QuitApp, true) => "退出应用前确认",
            (CloseTarget::QuitApp, false) => "Quit GitHunk?",
            (CloseTarget::CloseWindow, true) => "关闭窗口前确认",
            (CloseTarget::CloseWindow, false) => "Close Window?",
            (CloseTarget::BottomPanel, true) => "关闭底部面板前确认",
            (CloseTarget::BottomPanel, false) => "Close Bottom Panel?",
            (_, true) => "关闭标签页前确认",
            (_, false) => "Close Tab?",
        };
        let ok_text = match (is_quit, is_zh) {
            (true, true) => "仍然退出",
            (true, false) => "Quit Anyway",
            (false, true) => "仍然关闭",
            (false, false) => "Close Anyway",
        };
        let cancel_text = if is_zh { "取消" } else { "Cancel" };

        let mut lines = Vec::new();
        for blocker in &findings.blockers {
            lines.push(format!("• {}", blocker.message));
        }
        if is_zh {
            lines.push("继续操作将中断运行中的任务或丢失未保存的内容。".to_owned());
        } else {
            lines.push(
                "Continuing may interrupt running tasks or discard unsaved changes.".to_owned(),
            );
        }
        let description = lines.join("\n");
        let danger = cx.theme().colors.danger;

        window.open_alert_dialog(cx, move |alert, _, _| {
            let app_ok = app_weak.clone();
            let app_cancel = app_weak.clone();
            alert
                .title(title)
                .description(description.clone())
                .icon(Icon::new(AssetIconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(ok_text)
                .cancel_text(cancel_text)
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    app_ok
                        .update(cx, |app, cx| app.execute_close_target(target, window, cx))
                        .ok();
                    true
                })
                .on_cancel(move |_, _, cx| {
                    app_cancel
                        .update(cx, |app, _| {
                            app.tab_state.close_guard_in_flight = false;
                        })
                        .ok();
                    true
                })
        });
    }
}
