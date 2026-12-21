use std::collections::HashSet;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{App, Context, Entity, Styled as _, WeakEntity, Window};

use crate::shell::{AppShell, AppTabId, RepoTab, TerminalSessionGroup};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloseGuardFindings {
    pub running_commands: Vec<String>,
    pub unsaved_review_comments: usize,
    pub unsaved_review_drafts: usize,
}

impl CloseGuardFindings {
    pub fn has_blockers(&self) -> bool {
        !self.running_commands.is_empty()
            || self.unsaved_review_comments > 0
            || self.unsaved_review_drafts > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseTarget {
    SingleTab(usize),
    OtherTabs(AppTabId),
    TabsToRight(AppTabId),
    TabsToLeft(AppTabId),
    AllTabs,
    CloseWindow,
    QuitApp,
}

fn draft_key_repo_id(key: &str) -> Option<&str> {
    let rest = key
        .strip_prefix("commit:")
        .or_else(|| key.strip_prefix("range:"))?;
    rest.split(':').next().filter(|s| !s.is_empty())
}

impl AppShell {
    pub(crate) fn review_repo_id_for_tab(&self, tab: &Entity<RepoTab>, cx: &App) -> String {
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
                    .filter(|&i| self.tab_state.tabs[i].id != keep)
                    .collect()
            }
            CloseTarget::TabsToRight(anchor) => {
                let Some(anchor_idx) = self.app_tab_index(anchor) else {
                    return Vec::new();
                };
                (anchor_idx + 1..self.tab_state.tabs.len()).collect()
            }
            CloseTarget::TabsToLeft(anchor) => {
                let Some(anchor_idx) = self.app_tab_index(anchor) else {
                    return Vec::new();
                };
                (0..anchor_idx).collect()
            }
            CloseTarget::AllTabs | CloseTarget::CloseWindow | CloseTarget::QuitApp => {
                (0..self.tab_state.tabs.len()).collect()
            }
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
            let repo_id = self.review_repo_id_for_tab(repo, cx);
            if closing_set.contains(&idx) {
                closing_tab_ids.insert(repo.read(cx).id);
                closing_repo_ids.insert(repo_id);
            } else {
                remaining_repo_ids.insert(repo_id);
            }
        }
        (closing_tab_ids, closing_repo_ids, remaining_repo_ids)
    }

    pub fn unsaved_review_counts_for_tabs(
        &self,
        closing_indices: &[usize],
        check_all_drafts: bool,
        cx: &App,
    ) -> (usize, usize) {
        let (_, closing_repo_ids, remaining_repo_ids) =
            self.collect_tab_ids_and_repo_ids(closing_indices, cx);

        let mut unsaved_comments = 0usize;
        let mut unsaved_drafts = 0usize;
        let mut matched_active_key = false;
        let active_review_key = self.review_context(cx).map(|c| c.key);

        for (key, draft) in &self.review.drafts {
            let has_content = !draft.comments.is_empty() || !draft.summary.trim().is_empty();
            if !has_content {
                continue;
            }
            let affected = if check_all_drafts {
                true
            } else {
                draft_key_repo_id(key).is_some_and(|repo_id| {
                    closing_repo_ids.contains(repo_id) && !remaining_repo_ids.contains(repo_id)
                })
            };
            if affected {
                unsaved_comments += draft.comments.len();
                unsaved_drafts += 1;
                if active_review_key.as_deref() == Some(key.as_str()) {
                    matched_active_key = true;
                }
            }
        }

        // Also check an in-progress new comment typed in the popover that hasn't been committed to a draft yet.
        let active_tab_closing = check_all_drafts
            || self
                .tab_state
                .active_tab
                .is_some_and(|active| closing_indices.contains(&active));
        if active_tab_closing
            && self.review.pending.is_some()
            && self.review.editing_comment_id.is_none()
            && let Some(input) = self.review.comment_input.as_ref()
            && !input.read(cx).value().trim().is_empty()
        {
            unsaved_comments += 1;
            if !matched_active_key {
                unsaved_drafts += 1;
            }
        }

        (unsaved_comments, unsaved_drafts)
    }

    pub fn running_terminal_commands_for_tabs(
        &self,
        closing_indices: &[usize],
        include_fallback: bool,
        cx: &App,
    ) -> Vec<String> {
        let (closing_tab_ids, _, _) = self.collect_tab_ids_and_repo_ids(closing_indices, cx);
        let mut commands = Vec::new();
        let mut collect = |group: &TerminalSessionGroup| {
            for instance in &group.instances {
                for cmd in instance.view.read(cx).running_child_commands() {
                    if !commands.contains(&cmd) {
                        commands.push(cmd);
                    }
                }
            }
        };
        for ((tab_id, _), group) in &self.bottom_panel.terminal_sessions {
            if closing_tab_ids.contains(tab_id) {
                collect(group);
            }
        }
        if include_fallback {
            collect(&self.bottom_panel.fallback_terminal_sessions);
        }
        commands
    }

    fn terminal_shell_pids_for_tabs(
        &self,
        closing_indices: &[usize],
        include_fallback: bool,
        cx: &App,
    ) -> Vec<u32> {
        let (closing_tab_ids, _, _) = self.collect_tab_ids_and_repo_ids(closing_indices, cx);
        let mut shell_pids = Vec::new();
        let mut collect = |group: &TerminalSessionGroup| {
            for instance in &group.instances {
                let view = instance.view.read(cx);
                if let Some(pid) = view.shell_pid()
                    && !shell_pids.contains(&pid)
                {
                    shell_pids.push(pid);
                }
            }
        };
        for ((tab_id, _), group) in &self.bottom_panel.terminal_sessions {
            if closing_tab_ids.contains(tab_id) {
                collect(group);
            }
        }
        if include_fallback {
            collect(&self.bottom_panel.fallback_terminal_sessions);
        }
        shell_pids
    }

    pub fn inspect_close_guard_for_tabs(
        &self,
        closing_indices: &[usize],
        include_fallback: bool,
        cx: &App,
    ) -> CloseGuardFindings {
        let running_commands =
            self.running_terminal_commands_for_tabs(closing_indices, include_fallback, cx);
        let (unsaved_review_comments, unsaved_review_drafts) =
            self.unsaved_review_counts_for_tabs(closing_indices, include_fallback, cx);
        CloseGuardFindings {
            running_commands,
            unsaved_review_comments,
            unsaved_review_drafts,
        }
    }

    pub fn inspect_close_guard_for_app(&self, cx: &App) -> CloseGuardFindings {
        let all_indices: Vec<usize> = (0..self.tab_state.tabs.len()).collect();
        self.inspect_close_guard_for_tabs(&all_indices, true, cx)
    }

    pub fn request_close_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        let shell_pids = self.terminal_shell_pids_for_tabs(&all_indices, true, cx);
        let (unsaved_review_comments, unsaved_review_drafts) =
            self.unsaved_review_counts_for_tabs(&all_indices, true, cx);

        if shell_pids.is_empty() {
            let findings = CloseGuardFindings {
                running_commands: Vec::new(),
                unsaved_review_comments,
                unsaved_review_drafts,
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
            shell_pids,
            unsaved_review_comments,
            unsaved_review_drafts,
            window,
            cx,
        );
        false
    }

    fn request_close_target(
        &mut self,
        target: CloseTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_state.close_guard_in_flight {
            return;
        }
        let closing_indices = self.closing_indices_for_target(target);
        let is_app_wide = matches!(
            target,
            CloseTarget::AllTabs | CloseTarget::CloseWindow | CloseTarget::QuitApp
        );
        if closing_indices.is_empty() && !is_app_wide {
            return;
        }

        if cfg!(any(test, feature = "test-support")) {
            let findings =
                self.inspect_close_guard_for_tabs(&closing_indices, is_app_wide, cx);
            if !findings.has_blockers() {
                self.execute_close_target(target, window, cx);
            } else {
                self.tab_state.close_guard_in_flight = true;
                Self::open_close_guard_dialog(cx.weak_entity(), target, findings, window, cx);
            }
            return;
        }

        let shell_pids = self.terminal_shell_pids_for_tabs(&closing_indices, is_app_wide, cx);
        let (unsaved_review_comments, unsaved_review_drafts) =
            self.unsaved_review_counts_for_tabs(&closing_indices, is_app_wide, cx);

        if shell_pids.is_empty() {
            let findings = CloseGuardFindings {
                running_commands: Vec::new(),
                unsaved_review_comments,
                unsaved_review_drafts,
            };
            if !findings.has_blockers() {
                self.execute_close_target(target, window, cx);
            } else {
                self.tab_state.close_guard_in_flight = true;
                Self::open_close_guard_dialog(cx.weak_entity(), target, findings, window, cx);
            }
            return;
        }

        self.spawn_async_close_guard_check(
            target,
            shell_pids,
            unsaved_review_comments,
            unsaved_review_drafts,
            window,
            cx,
        );
    }

    fn spawn_async_close_guard_check(
        &mut self,
        target: CloseTarget,
        shell_pids: Vec<u32>,
        unsaved_review_comments: usize,
        unsaved_review_drafts: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tab_state.close_guard_in_flight = true;
        let pid_inspector = self
            .plugins
            .services()
            .get::<githunk_terminal::TerminalBackendKey>()
            .map(|factory| factory.pid_inspector());
        let window_handle = window.window_handle();
        let app_weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let running_commands = cx
                .background_executor()
                .spawn(async move {
                    pid_inspector.map_or_else(Vec::new, |inspect| inspect(&shell_pids))
                })
                .await;
            let findings = CloseGuardFindings {
                running_commands,
                unsaved_review_comments,
                unsaved_review_drafts,
            };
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

    fn discard_unsaved_reviews_for_closed_tabs(
        &mut self,
        closing_indices: &[usize],
        discard_all: bool,
        cx: &App,
    ) {
        if discard_all {
            self.review.drafts.clear();
            self.review.pending = None;
            self.review.pending_extra_snippets.clear();
            self.review.appending_snippet_target = None;
            self.review.active_popover = None;
            self.review.editing_comment_id = None;
            return;
        }
        let (_, closing_repo_ids, remaining_repo_ids) =
            self.collect_tab_ids_and_repo_ids(closing_indices, cx);
        self.review.drafts.retain(|key, _| {
            !draft_key_repo_id(key).is_some_and(|repo_id| {
                closing_repo_ids.contains(repo_id) && !remaining_repo_ids.contains(repo_id)
            })
        });
        if self
            .tab_state
            .active_tab
            .is_some_and(|active| closing_indices.contains(&active))
        {
            self.review.pending = None;
            self.review.pending_extra_snippets.clear();
            self.review.appending_snippet_target = None;
            self.review.active_popover = None;
            self.review.editing_comment_id = None;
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
                self.discard_unsaved_reviews_for_closed_tabs(&closing_indices, false, cx);
                self.close_tab(index, cx);
            }
            CloseTarget::OtherTabs(keep) => {
                self.discard_unsaved_reviews_for_closed_tabs(&closing_indices, false, cx);
                self.close_other_tabs(keep, cx);
            }
            CloseTarget::TabsToRight(anchor) => {
                self.discard_unsaved_reviews_for_closed_tabs(&closing_indices, false, cx);
                self.close_tabs_to_right(anchor, cx);
            }
            CloseTarget::TabsToLeft(anchor) => {
                self.discard_unsaved_reviews_for_closed_tabs(&closing_indices, false, cx);
                self.close_tabs_to_left(anchor, cx);
            }
            CloseTarget::AllTabs => {
                self.discard_unsaved_reviews_for_closed_tabs(&closing_indices, true, cx);
                self.close_all_tabs(cx);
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
        let is_window = matches!(target, CloseTarget::CloseWindow);

        let title = match (is_quit, is_window, is_zh) {
            (true, _, true) => "退出应用前确认",
            (true, _, false) => "Quit GitHunk?",
            (_, true, true) => "关闭窗口前确认",
            (_, true, false) => "Close Window?",
            (_, _, true) => "关闭标签页前确认",
            (_, _, false) => "Close Tab?",
        };
        let ok_text = match (is_quit, is_zh) {
            (true, true) => "仍然退出",
            (true, false) => "Quit Anyway",
            (false, true) => "仍然关闭",
            (false, false) => "Close Anyway",
        };
        let cancel_text = if is_zh { "取消" } else { "Cancel" };

        let mut lines = Vec::new();
        if !findings.running_commands.is_empty() {
            let count = findings.running_commands.len();
            let cmds = findings.running_commands.join(", ");
            if is_zh {
                lines.push(format!("• 有 {count} 个终端任务正在运行：{cmds}"));
            } else {
                lines.push(format!(
                    "• {count} terminal task(s) still running: {cmds}"
                ));
            }
        }
        if findings.unsaved_review_comments > 0 || findings.unsaved_review_drafts > 0 {
            let comments = findings.unsaved_review_comments;
            let drafts = findings.unsaved_review_drafts;
            if is_zh {
                if comments > 0 {
                    lines.push(format!(
                        "• 有 {comments} 条未保存的代码批注（共 {drafts} 份草稿）"
                    ));
                } else {
                    lines.push(format!("• 有 {drafts} 份未保存的代码评审草稿"));
                }
            } else if comments > 0 {
                lines.push(format!(
                    "• {comments} unsaved review comment(s) across {drafts} draft(s)"
                ));
            } else {
                lines.push(format!("• {drafts} unsaved review draft(s)"));
            }
        }
        if is_zh {
            lines.push("继续操作将中断运行中的终端任务或丢失未保存的批注内容。".to_owned());
        } else {
            lines.push(
                "Continuing may interrupt running terminal tasks or discard unsaved review drafts."
                    .to_owned(),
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
