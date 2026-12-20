use super::*;

impl AppShell {
    pub fn sync_pet_runtime(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (term_scope, _) = self.active_terminal_scope(cx);
        let active_term_view = match term_scope {
            Some(ref key) => self
                .bottom_panel
                .terminal_sessions
                .get(key)
                .and_then(TerminalSessionGroup::active_view),
            None => self.bottom_panel.fallback_terminal_sessions.active_view(),
        };
        self.bottom_panel.terminal_focused = self.bottom_panel.log_panel_open
            && !self.bottom_panel.log_panel_minimized
            && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
            && active_term_view.is_some_and(|view| {
                use gpui_kit::Focusable;
                view.read(cx).focus_handle(cx).is_focused(window)
            });

        // Read shared embedded bounds directly without calling `pet_controller.read(cx)`
        // during `AppShell::render`: GPUI records every `Entity::read` in the frame's
        // `accessed_entities`, which would invalidate `.cached()` and redraw the entire
        // main window on every 60fps pet animation tick.
        let win_size = githunk_pet::PetController::effective_window_size_from_bounds(
            self.pet_embedded_bounds.get(),
            window,
        );
        let rem_scale = f32::from(window.rem_size()) / 16.0;

        let modal_open = self.command_palette_open
            || self.pending_push_rejected.is_some()
            || self.pending_remote_branch_prompt.is_some()
            || self.pending_missing_git_lfs.is_some()
            || self.pending_force_remove_worktree.is_some();

        let (review_viewed, review_total) = self
            .review_context(cx)
            .map(|ctx| (0, self.review_total_files(&ctx, cx)))
            .unwrap_or((0, 0));

        let win_w_bits = win_size.0.to_bits();
        let win_h_bits = win_size.1.to_bits();
        let rem_scale_bits = rem_scale.to_bits();
        let active_tab = self.active_tab();

        // Zero-allocation fast path: avoid cloning `repo_name`/`busy_label` or
        // scanning `changes` for conflicts on every render frame when nothing
        // feeding the pet runtime has changed.
        let (fast, raw_busy_matches) = if let Some(tab) = active_tab.as_ref() {
            let repo = tab.read(cx);
            let is_busy = repo.shows_titlebar_progress();
            let raw_busy_ref = if is_busy { repo.busy.as_deref() } else { None };
            let changes = repo.changes();
            let snap = repo.snapshot.as_ref();
            let fast = PetRuntimeFastKey {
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
            let matches = self.last_pet_runtime_sync.as_ref().is_some_and(|prev| {
                prev.fast == fast && prev.raw_busy_label.as_deref() == raw_busy_ref
            });
            (fast, matches)
        } else {
            let raw_busy_ref = self.tab_state.open_busy.as_deref();
            let fast = PetRuntimeFastKey {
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
            let matches = self.last_pet_runtime_sync.as_ref().is_some_and(|prev| {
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
                    PetRepoAlertState::Conflict
                } else if snap.rebase_in_progress {
                    PetRepoAlertState::Rebasing
                } else if snap.bisect_in_progress {
                    PetRepoAlertState::Bisecting
                } else {
                    PetRepoAlertState::Normal
                }
            } else {
                PetRepoAlertState::Normal
            };
            (
                raw_busy,
                label,
                PetWorkspaceContext {
                    repo_name,
                    alert_state,
                    conflict_count,
                    dirty_count,
                    review_viewed,
                    review_total,
                },
            )
        } else {
            let open_busy = self.tab_state.open_busy.clone();
            (open_busy.clone(), open_busy, PetWorkspaceContext::default())
        };

        if let Some(prev) = self.last_pet_runtime_sync.as_ref()
            && prev.fast.win_w_bits == win_w_bits
            && prev.fast.win_h_bits == win_h_bits
            && prev.fast.rem_scale_bits == rem_scale_bits
            && prev.fast.is_busy == is_busy
            && prev.fast.modal_open == modal_open
            && prev.busy_label == busy_label
            && prev.workspace == workspace
        {
            self.last_pet_runtime_sync = Some(PetRuntimeSyncKey {
                fast,
                raw_busy_label,
                busy_label,
                workspace,
            });
            return;
        }
        self.last_pet_runtime_sync = Some(PetRuntimeSyncKey {
            fast,
            raw_busy_label,
            busy_label: busy_label.clone(),
            workspace: workspace.clone(),
        });

        // Deferred so the cached main view never records the controller as accessed;
        // otherwise every pet tick would redraw the main window.
        let controller = self.pet_controller.clone();
        cx.defer(move |cx| {
            controller.update(cx, |ctrl, cx| {
                ctrl.sync_window_and_busy(win_size, rem_scale, is_busy, busy_label, modal_open, cx);
                ctrl.sync_workspace_context(workspace, cx);
            });
        });
    }

    pub fn pet_git_event(&mut self, event: PetGitEvent, cx: &mut Context<Self>) {
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.trigger_git_event(event, cx);
        });
        if let Some(info) = self.active_repo_info(cx) {
            let plugin_event = match event {
                PetGitEvent::PushSuccess => Some(crate::plugin::WorkbenchEvent::Pushed {
                    origin: info.origin,
                    worktree_path: info.worktree_path,
                }),
                PetGitEvent::PullUpdated => Some(crate::plugin::WorkbenchEvent::Pulled {
                    origin: info.origin,
                    worktree_path: info.worktree_path,
                }),
                PetGitEvent::MergeConflict => {
                    Some(crate::plugin::WorkbenchEvent::ConflictStateChanged {
                        origin: info.origin,
                        worktree_path: info.worktree_path,
                        has_conflicts: true,
                    })
                }
                PetGitEvent::ConflictResolved => {
                    Some(crate::plugin::WorkbenchEvent::ConflictStateChanged {
                        origin: info.origin,
                        worktree_path: info.worktree_path,
                        has_conflicts: false,
                    })
                }
                _ => None,
            };
            if let Some(ev) = plugin_event {
                self.emit_plugin_event(ev, cx);
            }
        }
    }

    pub fn notify_terminal_pet_alert(
        &mut self,
        _view: &Entity<ui::TerminalView>,
        cx: &mut Context<Self>,
    ) {
        self.trigger_terminal_pet_alert(cx);
    }

    pub fn trigger_terminal_pet_alert(&mut self, cx: &mut Context<Self>) {
        if !self.settings_form.settings.pet.species.is_visible()
            || self.settings_form.settings.pet.quiet_mode
        {
            return;
        }
        let terminal_visible_and_focused = self.bottom_panel.log_panel_open
            && !self.bottom_panel.log_panel_minimized
            && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
            && self.bottom_panel.terminal_focused;
        if terminal_visible_and_focused {
            return;
        }
        let now = Instant::now();
        if self
            .bottom_panel
            .last_terminal_pet_alert
            .is_some_and(|prev| {
                now.saturating_duration_since(prev) < std::time::Duration::from_secs(15)
            })
        {
            return;
        }
        self.bottom_panel.last_terminal_pet_alert = Some(now);
        self.pet_git_event(PetGitEvent::TerminalCommandFinished, cx);
    }

    pub fn notify_pet_typing_pulse(&mut self, cx: &mut Context<Self>) {
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.notify_typing_pulse(cx);
        });
    }

    pub fn pet_commit_success(&mut self, summary: &str, cx: &mut Context<Self>) {
        let today_str = Local::now().date_naive().format("%Y-%m-%d").to_string();
        self.settings_form
            .settings
            .pet
            .journal
            .record_commit(&today_str);
        self.save_settings();
        self.sync_pet_controller_settings(cx);
        let first_line = summary.lines().next().unwrap_or("").to_owned();
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.trigger_commit_with_summary(&first_line, cx);
        });
        if let Some(info) = self.active_repo_info(cx) {
            self.emit_plugin_event(
                crate::plugin::WorkbenchEvent::Committed {
                    origin: info.origin,
                    worktree_path: info.worktree_path,
                    summary: first_line,
                },
                cx,
            );
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pet_file_reviewed(&mut self, cx: &mut Context<Self>) {
        let today_str = Local::now().date_naive().format("%Y-%m-%d").to_string();
        self.settings_form
            .settings
            .pet
            .journal
            .record_file_reviewed(&today_str);
        self.save_settings();
        self.sync_pet_controller_settings(cx);
    }

    pub fn set_pet_habitat(&mut self, habitat: PetHabitatMode, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.habitat != habitat {
            self.settings_form.settings.pet.habitat = habitat;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_species(&mut self, species: PetSpecies, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.species != species {
            let was_none = self.settings_form.settings.pet.species == PetSpecies::None;
            self.settings_form.settings.pet.species = species;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            if was_none && species != PetSpecies::None {
                self.refresh_pet_activity_summary(cx);
            }
            cx.notify();
        }
    }

    pub fn set_pet_nickname(&mut self, nickname: String, cx: &mut Context<Self>) {
        let sanitized = settings::PetSettings::sanitized_nickname(&nickname);
        if self.settings_form.settings.pet.nickname != sanitized {
            self.settings_form.settings.pet.nickname = sanitized;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_allow_wander(&mut self, allow: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.allow_wander != allow {
            self.settings_form.settings.pet.allow_wander = allow;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_wander_zone(&mut self, zone: PetWanderZone, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.wander_zone != zone {
            self.settings_form.settings.pet.wander_zone = zone;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_activity_scope(&mut self, scope: PetActivityScope, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.activity_scope != scope {
            self.settings_form.settings.pet.activity_scope = scope;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            self.refresh_pet_activity_summary(cx);
            cx.notify();
        }
    }

    pub fn set_pet_weekend_freeze(&mut self, freeze: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.weekend_streak_freeze != freeze {
            self.settings_form.settings.pet.weekend_streak_freeze = freeze;
            self.recompute_pet_growth(cx);
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_typing_accompaniment(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.typing_accompaniment != enabled {
            self.settings_form.settings.pet.typing_accompaniment = enabled;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_workspace_awareness(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.workspace_awareness != enabled {
            self.settings_form.settings.pet.workspace_awareness = enabled;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_daily_routine(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.daily_routine_enabled != enabled {
            self.settings_form.settings.pet.daily_routine_enabled = enabled;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_reduced_motion(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.reduced_motion != enabled {
            self.settings_form.settings.pet.reduced_motion = enabled;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_quiet_mode(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.quiet_mode != quiet {
            self.settings_form.settings.pet.quiet_mode = quiet;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }
}
