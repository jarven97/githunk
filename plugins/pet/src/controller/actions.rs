use crate::growth::compute_pet_growth;
use crate::model::{
    PetAccessory, PetFocusStatus, PetGitEvent, PetHabitatMode, PetReviewVerdict,
    PetRoutineActivity, PetScene, PetSpecies, PetTouchZone, PetWeatherMode,
};
use crate::runtime::{
    PetBubbleAction, PetClickOutcome, PetMotion, PetPointerReleaseOutcome, SPEECH_BUBBLE_DURATION,
};
use chrono::Local;
use gpui_kit::{App, Context, Entity, MouseButton, Pixels, Point, Window};
use web_time::{Duration, Instant};

use super::*;

impl PetController {
    pub fn trigger_git_event(&mut self, event: PetGitEvent, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        let msg = match event {
            PetGitEvent::CommitSuccess => Some(crate::tr("pet.event.commit")),
            PetGitEvent::PushSuccess => Some(crate::tr("pet.event.push")),
            PetGitEvent::PullUpdated => Some(crate::tr("pet.event.pull")),
            PetGitEvent::MergeSuccess => Some(crate::tr("pet.event.merge")),
            PetGitEvent::BranchSwitched => Some(crate::tr("pet.event.branch_switch")),
            PetGitEvent::StashSaved => Some(crate::tr("pet.event.stash")),
            PetGitEvent::TagCreated => Some(crate::tr("pet.event.tag")),
            PetGitEvent::MergeConflict => Some(crate::tr("pet.event.conflict")),
            PetGitEvent::OperationFailed => Some(crate::tr("pet.stumble_default")),
            PetGitEvent::LevelUpOrUnlock => Some(crate::tr("pet.event.unlock")),
            PetGitEvent::ConflictResolved => Some(crate::tr("pet.event.conflict_resolved")),
            PetGitEvent::RebaseSuccess => Some(crate::tr("pet.event.rebase_success")),
            PetGitEvent::OperationAborted => Some(crate::tr("pet.event.operation_aborted")),
            PetGitEvent::CherryPickSuccess => Some(crate::tr("pet.event.cherry_pick")),
            PetGitEvent::RevertSuccess => Some(crate::tr("pet.event.revert")),
            PetGitEvent::BisectMarked => Some(crate::tr("pet.event.bisect_marked")),
            PetGitEvent::BisectFound => Some(crate::tr("pet.event.bisect_found")),
            PetGitEvent::StashPopped => Some(crate::tr("pet.event.stash_popped")),
            PetGitEvent::WorktreeSwitched => Some(crate::tr("pet.event.worktree_switched")),
            PetGitEvent::SubmoduleEntered => Some(crate::tr("pet.event.submodule_entered")),
            PetGitEvent::HardResetCompleted => Some(crate::tr("pet.event.hard_reset")),
            PetGitEvent::RepoOpened => Some(crate::tr("pet.event.repo_opened")),
            PetGitEvent::ReviewAllViewed => Some(crate::tr("pet.event.review_all_viewed")),
            PetGitEvent::ReviewSubmitted(verdict) => Some(match verdict {
                PetReviewVerdict::Approved => crate::tr("pet.event.review_approved"),
                PetReviewVerdict::ChangesRequested => {
                    crate::tr("pet.event.review_changes_requested")
                }
                PetReviewVerdict::Commented => crate::tr("pet.event.review_commented"),
            }),
            PetGitEvent::TerminalCommandFinished => Some(crate::tr("pet.event.terminal_done")),
        };
        self.runtime
            .trigger_git_event(event, msg.map(|m| m.to_string()), self.growth.mood, now);
        match event {
            PetGitEvent::ConflictResolved => {
                self.settings.bond.record_conflict_resolved();
                self.award_bond(8, false, cx);
            }
            PetGitEvent::ReviewSubmitted(_) => {
                self.settings.bond.record_review_completed();
                self.award_bond(5, false, cx);
            }
            _ => {}
        }
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn award_bond(&mut self, points: u16, record_interaction: bool, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let today = Local::now().date_naive();
        let today_str = today.format("%Y-%m-%d").to_string();
        let (added, tier_upgraded) = self.settings.bond.add_points(points, &today_str);
        if record_interaction {
            self.settings.journal.record_interaction(&today_str);
        }
        self.growth = compute_pet_growth(&self.activity_summary, &self.settings, today);
        let unlocked_new = self.settings.merge_unlocks(&self.growth);
        self.runtime.bond_tier = self.settings.bond.tier();
        if tier_upgraded || unlocked_new {
            let now = Instant::now();
            self.runtime.trigger_git_event(
                PetGitEvent::LevelUpOrUnlock,
                Some(crate::tr("pet.event.unlock").to_string()),
                self.growth.mood,
                now,
            );
        }
        if added > 0 || record_interaction || unlocked_new {
            self.bump_card_revision();
            cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
        }
    }

    pub fn activate_bubble_action(&mut self, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        let Some(action) = self.runtime.active_bubble_action(now) else {
            return false;
        };
        self.runtime.clear_speech_bubble();
        match action {
            PetBubbleAction::OpenTerminal => cx.emit(PetControllerEvent::OpenTerminal),
        }
        cx.notify();
        true
    }

    pub fn trigger_stumble(&mut self, message: Option<String>, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        self.runtime.trigger_stumble(message, self.growth.mood, now);
        self.ensure_ticker(cx);
        cx.notify();
    }

    fn click_head_message(&self, now: Instant) -> String {
        let is_combo = self.runtime.pet_combo_count >= 2
            && self.runtime.last_petted_at.is_some_and(|prev| {
                now.saturating_duration_since(prev) <= crate::runtime::PET_COMBO_WINDOW
            });

        if is_combo {
            crate::tr("pet.combo_delight").to_string()
        } else if self.growth.today_commits > 0 {
            format!(
                "{}: {}",
                crate::tr("pet.today_commits_label"),
                self.growth.today_commits
            )
        } else {
            crate::tr("pet.petted_idle").to_string()
        }
    }

    pub fn handle_click(&mut self, cx: &mut Context<Self>) {
        self.handle_zone_click(PetTouchZone::Head, cx);
    }

    pub fn handle_zone_click(&mut self, zone: PetTouchZone, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        let fallback_msg = self.click_head_message(now);
        let outcome = self.runtime.trigger_random_click_interaction(
            zone,
            self.settings.species,
            fallback_msg,
            self.window_size_px,
            self.rem_scale,
            self.settings.wander_zone,
            self.cursor_px,
            self.growth.mood,
            now,
        );
        if outcome == PetClickOutcome::OutfitChange {
            let seed = self.runtime.next_rand_u64();
            let next = PetAccessory::random_other(self.settings.accessory, seed);
            self.settings.accessory = next;
            let label = next.map(|a| a.label());
            self.runtime
                .trigger_outfit_change(label.as_deref(), self.growth.mood, now);
            cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
        }
        self.award_bond(2, true, cx);
        self.ensure_ticker(cx);
        cx.notify();
    }

    /// Randomly switches the pet to a different outfit (or bare look) and persists the change.
    pub fn randomize_outfit(&mut self, cx: &mut Context<Self>) -> Option<PetAccessory> {
        if !self.settings.species.is_visible() {
            return self.settings.accessory;
        }
        let now = Instant::now();
        let seed = self.runtime.next_rand_u64();
        let next = PetAccessory::random_other(self.settings.accessory, seed);
        self.settings.accessory = next;
        let label = next.map(|a| a.label());
        self.runtime
            .trigger_outfit_change(label.as_deref(), self.growth.mood, now);
        self.bump_card_revision();
        cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
        self.award_bond(2, true, cx);
        self.ensure_ticker(cx);
        cx.notify();
        next
    }

    /// Sends the pet running a full lap around the app window perimeter.
    pub fn trigger_perimeter_lap(&mut self, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        self.runtime.trigger_perimeter_lap(self.growth.mood, now);
        self.award_bond(2, true, cx);
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn feed_treat(&mut self, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        self.runtime
            .trigger_feed_treat(self.settings.species, self.growth.mood, now);
        self.award_bond(4, true, cx);
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn do_trick(&mut self, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        self.runtime
            .trigger_trick(self.settings.species, self.growth.mood, now);
        self.award_bond(3, true, cx);
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn handle_double_click(&mut self, cx: &mut Context<Self>) {
        self.do_trick(cx);
    }

    pub fn toggle_cursor_chase(&mut self, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        let was_docked = self.settings.habitat == PetHabitatMode::Docked;
        let next = !self.runtime.cursor_chase;
        if next && was_docked {
            self.settings.habitat = PetHabitatMode::FreeRoam;
            self.runtime
                .set_habitat(PetHabitatMode::FreeRoam, self.growth.mood, now);
            cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
        }
        self.runtime.set_cursor_chase(next, self.growth.mood, now);
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn handle_scroll_tickle(&mut self, delta_y: f32, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        self.runtime
            .trigger_scroll_tickle(delta_y, self.growth.mood, now);
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn handle_hover_change(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.runtime.hovering_pet == hovered {
            return;
        }
        self.runtime.hovering_pet = hovered;
        if hovered {
            self.runtime.physics.trigger_ear_twitch(true);
            self.ensure_ticker(cx);
            cx.notify();
        }
    }

    pub fn handle_docked_mouse_down(&mut self, origin_px: (f32, f32), cx: &mut Context<Self>) {
        self.runtime.begin_docked_press(origin_px);
        cx.notify();
    }

    pub fn handle_docked_mouse_down_with_clicks(
        &mut self,
        origin_px: (f32, f32),
        click_count: usize,
        cx: &mut Context<Self>,
    ) {
        if click_count >= 2 {
            self.do_trick(cx);
            return;
        }
        self.handle_docked_mouse_down(origin_px, cx);
    }

    pub fn handle_roam_mouse_down(&mut self, origin_px: (f32, f32), cx: &mut Context<Self>) {
        self.runtime.begin_roam_press(origin_px);
        cx.notify();
    }

    pub fn handle_roam_mouse_down_with_meta(
        &mut self,
        origin_px: (f32, f32),
        click_count: usize,
        zone: PetTouchZone,
        cx: &mut Context<Self>,
    ) {
        if click_count >= 2 {
            self.runtime.pending_click_zone = None;
            self.do_trick(cx);
            return;
        }
        self.runtime.pending_click_zone = Some(zone);
        self.handle_roam_mouse_down(origin_px, cx);
    }
}

/// Result of evaluating whether a host window pointer-move event should drive
/// pet gaze tracking, roaming chase, or floating-window pointer capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PetPointerMovePlan {
    pub should_track: bool,
    pub roaming: bool,
    pub suppress_floating_capture: bool,
    pub skip_floating_update: bool,
}

impl PetController {
    /// Evaluates whether a host window pointer-move at `cursor` should update
    /// the pet controller and floating-window hover tracking.
    pub fn plan_window_mouse_move(
        &self,
        cursor: (f32, f32),
        win_size: (f32, f32),
        pointer_pressed: bool,
    ) -> PetPointerMovePlan {
        let roaming =
            self.settings.species.is_visible() && self.runtime.habitat == PetHabitatMode::FreeRoam;
        let pointer_tracking = self.runtime.is_pointer_tracking();
        let suppress_floating_capture = pointer_pressed && !pointer_tracking;
        let rem_scale = self.rem_scale.clamp(0.5, 4.0);
        let pet_size = (
            (crate::ROAM_PET_BASE_W_PX * rem_scale).round().max(1.0),
            (crate::ROAM_PET_BASE_H_PX * rem_scale).round().max(1.0),
        );
        let (px_left, px_top) = self.runtime.clamped_pixel_pos(win_size, pet_size);
        let should_track = if pointer_tracking || self.runtime.cursor_chase {
            true
        } else if roaming {
            let cx_pet = px_left + pet_size.0 * 0.5;
            let cy_pet = px_top + pet_size.1 * 0.5;
            let dx = cursor.0 - cx_pet;
            let dy = cursor.1 - cy_pet;
            let max_radius = crate::CURSOR_LOOK_RADIUS_PX * rem_scale;
            dx * dx + dy * dy <= max_radius * max_radius
                || self.runtime.physics.has_cursor_look_target()
        } else {
            false
        };
        let skip_floating_update = if !roaming
            || should_track
            || suppress_floating_capture
            || self.floating_pointer_over()
        {
            false
        } else {
            let win_w = (crate::FLOATING_PET_WINDOW_BASE_W_PX * rem_scale)
                .round()
                .max(pet_size.0);
            let win_h = (crate::FLOATING_PET_WINDOW_BASE_H_PX * rem_scale)
                .round()
                .max(pet_size.1);
            let near_floating = cursor.0 >= px_left - win_w
                && cursor.0 <= px_left + pet_size.0 + win_w
                && cursor.1 >= px_top - win_h
                && cursor.1 <= px_top + pet_size.1 + win_h;
            !near_floating
                && self.floating_pointer_px().is_some_and(|prev| {
                    (cursor.0 - prev.0).abs() < 8.0 && (cursor.1 - prev.1).abs() < 8.0
                })
        };
        PetPointerMovePlan {
            should_track,
            roaming,
            suppress_floating_capture,
            skip_floating_update,
        }
    }

    /// Dispatches a host window mouse-move event into `controller`, optionally
    /// synchronizing floating-window pointer capture (desktop host).
    pub fn dispatch_host_mouse_move(
        controller: &Entity<Self>,
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
        sync_floating_pointer: bool,
        window: &Window,
        cx: &mut App,
    ) {
        let (cursor, win_size, plan) = {
            let ctrl = controller.read(cx);
            let cursor = ctrl.to_local_cursor(position);
            let win_size = ctrl.effective_window_size(window);
            let plan = ctrl.plan_window_mouse_move(cursor, win_size, pressed_button.is_some());
            (cursor, win_size, plan)
        };
        let needs_floating = sync_floating_pointer && plan.roaming && !plan.skip_floating_update;
        if !plan.should_track && !needs_floating {
            return;
        }
        controller.update(cx, |ctrl, cx| {
            if plan.should_track {
                ctrl.handle_window_mouse_move(cursor, win_size, cx);
            }
            if sync_floating_pointer {
                if plan.suppress_floating_capture {
                    if ctrl.floating_pointer_over() {
                        ctrl.clear_floating_pointer(cx);
                    }
                } else if plan.roaming {
                    ctrl.update_floating_pointer(cursor, cx);
                }
            }
        });
    }

    /// Dispatches a host window mouse-up event into `controller` if it is
    /// currently tracking an active pointer drag or interaction.
    pub fn dispatch_host_mouse_up(
        controller: &Entity<Self>,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut App,
    ) {
        let (cursor, win_size) = {
            let ctrl = controller.read(cx);
            if !ctrl.runtime.is_pointer_tracking() {
                return;
            }
            (
                ctrl.to_local_cursor(position),
                ctrl.effective_window_size(window),
            )
        };
        controller.update(cx, |ctrl, cx| {
            ctrl.handle_window_mouse_up(cursor, win_size, cx);
        });
    }

    pub fn handle_window_mouse_move(
        &mut self,
        cursor: (f32, f32),
        window_size_px: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        self.cursor_px = Some(cursor);
        self.window_size_px = window_size_px;
        let now = Instant::now();

        if self.runtime.is_pointer_tracking() {
            if self
                .runtime
                .update_pointer_move(cursor, window_size_px, self.growth.mood, now)
            {
                self.ensure_ticker(cx);
                cx.notify();
            }
            return;
        }

        if self.settings.species.is_visible() && self.runtime.habitat == PetHabitatMode::FreeRoam {
            let rub_activated = self.runtime.update_roam_cursor_attention(
                Some(cursor),
                window_size_px,
                self.rem_scale,
                self.growth.mood,
                now,
            );
            if rub_activated {
                self.runtime.set_speech_bubble(
                    crate::tr("pet.rub_purr").to_string(),
                    SPEECH_BUBBLE_DURATION,
                    None,
                    now,
                );
                if self.last_rub_bond_at.is_none_or(|prev| {
                    now.saturating_duration_since(prev) >= Duration::from_secs(4)
                }) {
                    self.last_rub_bond_at = Some(now);
                    self.award_bond(3, true, cx);
                }
                self.ensure_ticker(cx);
                cx.notify();
            } else if self.runtime.cursor_chase || self.runtime.physics.is_animating_actively() {
                self.ensure_ticker(cx);
            }
        }
    }

    pub fn handle_window_mouse_up(
        &mut self,
        cursor: (f32, f32),
        window_size_px: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        if !self.runtime.is_pointer_tracking() {
            return;
        }
        self.window_size_px = window_size_px;
        let outcome = self.runtime.finish_pointer_up(
            cursor,
            window_size_px,
            self.growth.mood,
            Instant::now(),
        );
        match outcome {
            PetPointerReleaseOutcome::Clicked => {
                if self.settings.habitat != self.runtime.habitat {
                    self.settings.habitat = self.runtime.habitat;
                    self.settings.roam_pos = self.runtime.pos_norm;
                    cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
                }
                let zone = self
                    .runtime
                    .pending_click_zone
                    .take()
                    .unwrap_or(PetTouchZone::Head);
                self.handle_zone_click(zone, cx);
            }
            PetPointerReleaseOutcome::DockedInStatusBar => {
                self.runtime.pending_click_zone = None;
                self.settings.habitat = PetHabitatMode::Docked;
                cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
                self.ensure_ticker(cx);
                cx.notify();
            }
            PetPointerReleaseOutcome::DroppedInWindow(norm) => {
                self.runtime.pending_click_zone = None;
                self.settings.habitat = PetHabitatMode::FreeRoam;
                self.settings.roam_pos = norm;
                cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
                self.ensure_ticker(cx);
                cx.notify();
            }
            PetPointerReleaseOutcome::None => {
                self.runtime.pending_click_zone = None;
            }
        }
    }

    pub fn set_habitat(&mut self, habitat: PetHabitatMode, cx: &mut Context<Self>) {
        self.settings.habitat = habitat;
        self.runtime
            .set_habitat(habitat, self.growth.mood, Instant::now());
        self.bump_card_revision();
        cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
        if self.settings.species.is_visible() {
            self.ensure_ticker(cx);
        }
        cx.notify();
    }

    pub fn start_focus_session(&mut self, minutes: u32, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        self.runtime.clear_scene();
        self.runtime.target_norm = None;
        self.runtime.pending_focus_completed_minutes = None;
        self.runtime.focus.start(minutes);
        self.runtime.motion = self.runtime.resolve_motion(self.growth.mood, now);
        self.bump_card_revision();
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn toggle_focus_pause(&mut self, cx: &mut Context<Self>) {
        match self.runtime.focus.status {
            PetFocusStatus::Running => self.runtime.focus.pause(),
            PetFocusStatus::Paused => self.runtime.focus.resume(),
            PetFocusStatus::Idle | PetFocusStatus::Completed => return,
        }
        let now = Instant::now();
        self.runtime.motion = self.runtime.resolve_motion(self.growth.mood, now);
        self.bump_card_revision();
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn stop_focus_session(&mut self, cx: &mut Context<Self>) {
        self.runtime.focus.stop();
        self.runtime.pending_focus_completed_minutes = None;
        let now = Instant::now();
        self.runtime.motion = self.runtime.resolve_motion(self.growth.mood, now);
        self.bump_card_revision();
        cx.notify();
    }

    pub fn start_focus_break(&mut self, cx: &mut Context<Self>) {
        self.runtime.focus.stop();
        self.runtime.pending_focus_completed_minutes = None;
        let now = Instant::now();
        self.runtime.trigger_scene(
            PetScene::BeachSunbathe,
            Duration::from_secs(5 * 60),
            None,
            self.growth.mood,
            now,
        );
        self.bump_card_revision();
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn toggle_habitat(&mut self, cx: &mut Context<Self>) {
        let next = match self.runtime.habitat {
            PetHabitatMode::Docked => PetHabitatMode::FreeRoam,
            PetHabitatMode::FreeRoam => PetHabitatMode::Docked,
        };
        self.set_habitat(next, cx);
    }

    pub fn toggle_allow_wander(&mut self, cx: &mut Context<Self>) {
        self.settings.allow_wander = !self.settings.allow_wander;
        if !self.settings.allow_wander {
            self.runtime.target_norm = None;
            self.runtime.next_wander_at = None;
        }
        cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
        cx.notify();
    }

    pub fn toggle_quiet_mode(&mut self, cx: &mut Context<Self>) {
        let quiet = !self.settings.quiet_mode;
        self.settings.quiet_mode = quiet;
        self.runtime.quiet_mode = quiet;
        if quiet {
            self.runtime.clear_speech_bubble();
            self.runtime.target_norm = None;
            self.runtime.next_wander_at = None;
            self.runtime.cursor_chase = false;
            self.runtime.cursor_chase_until = None;
            self.runtime.cursor_chase_moving = false;
            self.runtime.motion = self
                .runtime
                .resolve_motion(self.growth.mood, Instant::now());
        }
        self.bump_card_revision();
        cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
        cx.notify();
    }

    pub fn set_weather_mode(&mut self, mode: PetWeatherMode, cx: &mut Context<Self>) {
        self.settings.weather_mode = mode;
        self.runtime.sync_weather_mode(mode, Instant::now());
        cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
        if self.settings.species.is_visible() {
            self.ensure_ticker(cx);
        }
        cx.notify();
    }

    pub fn trigger_scene(&mut self, scene: PetScene, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        if scene != PetScene::None && self.runtime.active_scene == scene {
            self.runtime.clear_scene();
            self.runtime.motion = self.runtime.resolve_motion(self.growth.mood, now);
            cx.notify();
            return;
        }
        let (duration, bubble) = match scene {
            PetScene::BeachSunbathe => (Duration::from_secs(45), None),
            PetScene::NightSleep => (Duration::from_secs(60), None),
            PetScene::Mischief => (Duration::from_secs(16), None),
            PetScene::None => (Duration::ZERO, None),
        };
        self.runtime
            .trigger_scene(scene, duration, bubble, self.growth.mood, now);
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn trigger_routine_preview(
        &mut self,
        activity: PetRoutineActivity,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        self.runtime
            .trigger_routine_preview(activity, self.growth.mood, now);
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn trigger_stroll_now(&mut self, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        let was_docked = self.settings.habitat == PetHabitatMode::Docked;
        self.runtime.trigger_stroll_now(
            self.window_size_px,
            self.rem_scale,
            self.settings.wander_zone,
            self.cursor_px,
            self.growth.mood,
            now,
        );
        if was_docked {
            self.settings.habitat = PetHabitatMode::FreeRoam;
            self.bump_card_revision();
            cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
        }
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn throw_toy(&mut self, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        let was_docked = self.settings.habitat == PetHabitatMode::Docked;
        self.runtime
            .throw_toy(self.window_size_px, self.rem_scale, self.growth.mood, now);
        self.runtime.set_speech_bubble(
            crate::tr("pet.toy_play").to_string(),
            SPEECH_BUBBLE_DURATION,
            None,
            now,
        );
        if was_docked {
            self.settings.habitat = PetHabitatMode::FreeRoam;
        }
        self.award_bond(3, true, cx);
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn rally_toy(&mut self, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        let rally_msg = crate::tr("pet.toy_rally").to_string();
        let combo_msg = crate::tr("pet.combo_delight").to_string();
        if let Some(count) = self.runtime.rally_toy(
            self.window_size_px,
            self.rem_scale,
            rally_msg,
            combo_msg,
            self.growth.mood,
            now,
        ) {
            self.award_bond(if count >= 3 { 5 } else { 3 }, true, cx);
            self.ensure_ticker(cx);
            cx.notify();
        }
    }

    pub fn hide_pet(&mut self, cx: &mut Context<Self>) {
        self.settings.species = PetSpecies::None;
        self.bump_card_revision();
        cx.emit(PetControllerEvent::SettingsChanged(self.settings.clone()));
        cx.notify();
    }

    pub fn open_growth_card(&self, cx: &mut Context<Self>) {
        cx.emit(PetControllerEvent::OpenGrowthCard);
    }

    pub fn open_settings(&self, cx: &mut Context<Self>) {
        cx.emit(PetControllerEvent::OpenSettings);
    }

    pub fn card_motion_and_tick(&self) -> (PetMotion, u32) {
        (self.runtime.motion, self.runtime.anim_tick)
    }
}
