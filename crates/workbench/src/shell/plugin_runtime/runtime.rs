use super::*;

impl AppShell {
    pub fn sync_plugin_runtime(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (term_scope, _) = self.active_terminal_scope(cx);
        let active_term_view = match term_scope {
            Some(ref key) => self
                .bottom_panel
                .terminal_sessions
                .get(key)
                .and_then(TerminalSessionGroup::active_view),
            None => self.bottom_panel.fallback_terminal_sessions.active_view(),
        };
        self.bottom_panel.terminal_focused = self.is_active_log_panel_open()
            && !self.is_active_log_panel_minimized()
            && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
            && active_term_view.is_some_and(|view| {
                use gpui_kit::Focusable;
                view.read(cx).focus_handle(cx).is_focused(window)
            });

        let win_size = if let Some((_, _, w, h)) = self.embedded_bounds.get()
            && w > 1.0
            && h > 1.0
        {
            (w, h)
        } else {
            let vp = window.viewport_size();
            (f32::from(vp.width), f32::from(vp.height))
        };
        let rem_scale = f32::from(window.rem_size()) / 16.0;

        let modal_open = self.command_palette_open
            || self.pending_push_rejected.is_some()
            || self.pending_remote_branch_prompt.is_some()
            || self.pending_missing_git_lfs.is_some()
            || self.pending_force_remove_worktree.is_some();

        let (review_viewed, review_total) = self
            .plugins
            .services()
            .get::<githunk_plugin_review_api::ReviewRuntimeServiceKey>()
            .and_then(|svc| svc.active_review_total_files(cx))
            .map(|total| (0, total))
            .unwrap_or((0, 0));

        let win_w_bits = win_size.0.to_bits();
        let win_h_bits = win_size.1.to_bits();
        let rem_scale_bits = rem_scale.to_bits();
        let active_tab = self.active_tab();

        // Zero-allocation fast path: avoid cloning `repo_name`/`busy_label` or
        // scanning `changes` for conflicts on every render frame when nothing
        // feeding plugin runtime has changed.
        let (fast, raw_busy_matches) = if let Some(tab) = active_tab.as_ref() {
            let repo = tab.read(cx);
            let is_busy = repo.shows_titlebar_progress();
            let raw_busy_ref = if is_busy { repo.busy.as_deref() } else { None };
            let changes = repo.changes();
            let snap = repo.snapshot.as_ref();
            let fast = PluginRuntimeFastKey {
                win_w_bits,
                win_h_bits,
                rem_scale_bits,
                is_busy,
                modal_open,
                review_viewed,
                review_total,
                active_tab_id: Some(repo.id),
                active_tab_generation: repo.generation,
                changes_ptr: changes.as_ptr() as usize,
                changes_len: changes.len(),
                merge_head_present: snap.is_some_and(|s| s.merge_head.is_some()),
                rebase_in_progress: snap.is_some_and(|s| s.rebase_in_progress),
                bisect_in_progress: snap.is_some_and(|s| s.bisect_in_progress),
            };
            let matches = self.last_plugin_runtime_sync.as_ref().is_some_and(|prev| {
                prev.fast == fast && prev.raw_busy_label.as_deref() == raw_busy_ref
            });
            (fast, matches)
        } else {
            let raw_busy_ref = self.tab_state.open_busy.as_deref();
            let fast = PluginRuntimeFastKey {
                win_w_bits,
                win_h_bits,
                rem_scale_bits,
                is_busy: raw_busy_ref.is_some(),
                modal_open,
                review_viewed,
                review_total,
                active_tab_id: None,
                active_tab_generation: 0,
                changes_ptr: 0,
                changes_len: 0,
                merge_head_present: false,
                rebase_in_progress: false,
                bisect_in_progress: false,
            };
            let matches = self.last_plugin_runtime_sync.as_ref().is_some_and(|prev| {
                prev.fast == fast && prev.raw_busy_label.as_deref() == raw_busy_ref
            });
            (fast, matches)
        };

        if raw_busy_matches {
            return;
        }

        let is_busy = fast.is_busy;
        let (raw_busy_label, busy_label, workspace) = if let Some(tab) = active_tab.as_ref() {
            let repo = tab.read(cx);
            let raw_busy = if is_busy { repo.busy.clone() } else { None };
            let label = if is_busy {
                raw_busy
                    .clone()
                    .or_else(|| Some(t!("common.loading").to_string()))
            } else {
                None
            };
            let repo_name = repo.repo_name();
            let changes = repo.changes();
            let dirty_count = changes.len();
            let conflict_count = changes.iter().filter(|c| c.is_conflict()).count();
            let alert_state = if let Some(snap) = repo.snapshot.as_ref() {
                if conflict_count > 0 || snap.merge_head.is_some() {
                    WorkspaceAlertState::Conflict
                } else if snap.rebase_in_progress {
                    WorkspaceAlertState::Rebasing
                } else if snap.bisect_in_progress {
                    WorkspaceAlertState::Bisecting
                } else {
                    WorkspaceAlertState::Normal
                }
            } else {
                WorkspaceAlertState::Normal
            };
            (
                raw_busy,
                label,
                RuntimeWorkspaceSnapshot {
                    repo_name: (!repo_name.is_empty()).then_some(repo_name),
                    alert_state,
                    conflict_count,
                    dirty_count,
                    review_viewed,
                    review_total,
                },
            )
        } else {
            let open_busy = self.tab_state.open_busy.clone();
            (
                open_busy.clone(),
                open_busy,
                RuntimeWorkspaceSnapshot::default(),
            )
        };

        if let Some(prev) = self.last_plugin_runtime_sync.as_ref()
            && prev.fast.win_w_bits == win_w_bits
            && prev.fast.win_h_bits == win_h_bits
            && prev.fast.rem_scale_bits == rem_scale_bits
            && prev.fast.is_busy == is_busy
            && prev.fast.modal_open == modal_open
            && prev.busy_label == busy_label
            && prev.workspace == workspace
        {
            self.last_plugin_runtime_sync = Some(PluginRuntimeSyncKey {
                fast,
                raw_busy_label,
                busy_label,
                workspace,
            });
            return;
        }
        self.last_plugin_runtime_sync = Some(PluginRuntimeSyncKey {
            fast,
            raw_busy_label,
            busy_label: busy_label.clone(),
            workspace: workspace.clone(),
        });

        self.emit_plugin_event(
            WorkbenchEvent::WorkspaceRuntimeSync {
                window_width_bits: win_w_bits,
                window_height_bits: win_h_bits,
                rem_scale_bits,
                is_busy,
                busy_label,
                modal_open,
                repo_name: workspace.repo_name,
                alert_state: workspace.alert_state,
                conflict_count: workspace.conflict_count,
                dirty_count: workspace.dirty_count,
                review_viewed: workspace.review_viewed,
                review_total: workspace.review_total,
            },
            cx,
        );
    }

    pub fn emit_git_operation_event(&mut self, kind: GitOperationKind, cx: &mut Context<Self>) {
        if let Some(info) = self.active_repo_info(cx) {
            let structured = match kind {
                GitOperationKind::PushSuccess => Some(WorkbenchEvent::Pushed {
                    origin: info.origin,
                    worktree_path: info.worktree_path,
                }),
                GitOperationKind::PullUpdated => Some(WorkbenchEvent::Pulled {
                    origin: info.origin,
                    worktree_path: info.worktree_path,
                }),
                GitOperationKind::MergeConflict => Some(WorkbenchEvent::ConflictStateChanged {
                    origin: info.origin,
                    worktree_path: info.worktree_path,
                    has_conflicts: true,
                }),
                GitOperationKind::ConflictResolved => Some(WorkbenchEvent::ConflictStateChanged {
                    origin: info.origin,
                    worktree_path: info.worktree_path,
                    has_conflicts: false,
                }),
                _ => None,
            };
            if let Some(ev) = structured {
                self.emit_plugin_event(ev, cx);
                return;
            }
        }
        self.emit_plugin_event(WorkbenchEvent::GitOperationCompleted { kind }, cx);
    }

    pub fn notify_terminal_command_alert(
        &mut self,
        _view: &Entity<ui::TerminalView>,
        cx: &mut Context<Self>,
    ) {
        self.trigger_terminal_command_alert(cx);
    }

    pub fn trigger_terminal_command_alert(&mut self, cx: &mut Context<Self>) {
        let terminal_visible_and_focused = self.is_active_log_panel_open()
            && !self.is_active_log_panel_minimized()
            && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
            && self.bottom_panel.terminal_focused;
        if terminal_visible_and_focused {
            return;
        }
        let now = Instant::now();
        if self
            .bottom_panel
            .last_terminal_command_alert
            .is_some_and(|prev| {
                now.saturating_duration_since(prev) < std::time::Duration::from_secs(15)
            })
        {
            return;
        }
        self.bottom_panel.last_terminal_command_alert = Some(now);
        self.emit_git_operation_event(GitOperationKind::TerminalCommandFinished, cx);
    }

    pub fn notify_typing_pulse(&mut self, cx: &mut Context<Self>) {
        self.emit_plugin_event(WorkbenchEvent::TypingPulse, cx);
    }

    pub fn notify_commit_success(&mut self, summary: &str, cx: &mut Context<Self>) {
        let first_line = summary.lines().next().unwrap_or("").to_owned();
        if let Some(info) = self.active_repo_info(cx) {
            self.emit_plugin_event(
                WorkbenchEvent::Committed {
                    origin: info.origin,
                    worktree_path: info.worktree_path,
                    summary: first_line,
                },
                cx,
            );
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn notify_file_reviewed(&mut self, cx: &mut Context<Self>) {
        self.emit_plugin_event(
            WorkbenchEvent::GitOperationCompleted {
                kind: GitOperationKind::FileReviewed,
            },
            cx,
        );
    }
}
