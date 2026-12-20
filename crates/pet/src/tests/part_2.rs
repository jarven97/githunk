use super::*;

#[test]
fn zone_petting_triggers_belly_tickle_and_tail_poke_facing_flip() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::default();
    assert_eq!(rt.facing, PetFacing::Right);

    rt.trigger_zone_touch(PetTouchZone::Belly, "head".into(), PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::BellyTickle);
    let expected_belly = crate::tr("pet.touch.belly_tickle");
    assert_eq!(rt.active_speech_bubble(now), Some(expected_belly.as_str()));

    rt.trigger_zone_touch(
        PetTouchZone::Tail,
        "head".into(),
        PetMood::Chill,
        now + Duration::from_millis(50),
    );
    assert_eq!(rt.motion, PetMotion::TailPoke);
    assert_eq!(rt.facing, PetFacing::Left);
    let expected_tail = crate::tr("pet.touch.tail_poke");
    assert_eq!(
        rt.active_speech_bubble(now + Duration::from_millis(50)),
        Some(expected_tail.as_str())
    );
}

#[test]
fn cursor_chase_approaches_stops_at_safe_distance_and_cancels_on_modal() {
    let mut now = Instant::now();
    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        ..Default::default()
    };
    let win = (1280.0, 800.0);
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.1, 0.5));
    rt.set_cursor_chase(true, PetMood::Chill, now);
    assert!(rt.cursor_chase);

    let cursor = (900.0, 420.0);
    for _ in 0..260 {
        now += Duration::from_millis(16);
        rt.step(
            0.016,
            win,
            1.0,
            &settings,
            PetMood::Chill,
            Some(cursor),
            false,
            now,
        );
    }
    let pet_size = (crate::ROAM_PET_BASE_W_PX, crate::ROAM_PET_BASE_H_PX);
    let (px, py) = rt.clamped_pixel_pos(win, pet_size);
    let dist = ((px + pet_size.0 * 0.5) - cursor.0).hypot((py + pet_size.1 * 0.5) - cursor.1);
    assert!(
        (46.0..=72.0).contains(&dist),
        "expected safe chase distance near 48px, got {dist}"
    );

    // Opening a modal auto-cancels cursor chase cleanly
    now += Duration::from_millis(16);
    rt.step(
        0.016,
        win,
        1.0,
        &settings,
        PetMood::Chill,
        Some(cursor),
        true,
        now,
    );
    assert!(!rt.cursor_chase);
}

#[test]
fn scroll_tickle_and_toss_momentum_stay_within_safe_area() {
    let mut now = Instant::now();
    let win = (960.0, 640.0);
    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        ..Default::default()
    };
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    rt.trigger_scroll_tickle(1.0, PetMood::Chill, now);
    assert_eq!(rt.session_interactions, 1);
    assert!(rt.physics.jump_vel > 0.0);

    // Simulate a fast rightward drag and toss near the right edge
    rt.begin_roam_press((700.0, 320.0));
    now += Duration::from_millis(16);
    assert!(rt.update_pointer_move((760.0, 320.0), win, PetMood::Chill, now));
    now += Duration::from_millis(16);
    assert!(rt.update_pointer_move((830.0, 320.0), win, PetMood::Chill, now));
    let outcome = rt.finish_pointer_up((830.0, 320.0), win, PetMood::Chill, now);
    assert!(matches!(
        outcome,
        PetPointerReleaseOutcome::DroppedInWindow(_)
    ));
    assert!(rt.toss_vx_px > 0.0);

    for _ in 0..40 {
        now += Duration::from_millis(16);
        rt.step(0.016, win, 1.0, &settings, PetMood::Chill, None, false, now);
        assert!(rt.pos_norm.0 >= 0.0 && rt.pos_norm.0 <= 1.0);
        assert!(rt.pos_norm.1 >= 0.0 && rt.pos_norm.1 <= 1.0);
    }
}

#[test]
fn git_events_stash_saved_and_tag_created_celebrate_with_labels() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::default();
    let expected_stash = crate::tr("pet.event.stash").to_string();
    let expected_tag = crate::tr("pet.event.tag").to_string();

    rt.trigger_git_event(
        PetGitEvent::StashSaved,
        Some(expected_stash.clone()),
        PetMood::Chill,
        now,
    );
    assert_eq!(rt.motion, PetMotion::Celebrate);
    assert_eq!(rt.active_speech_bubble(now), Some(expected_stash.as_str()));

    rt.trigger_git_event(
        PetGitEvent::TagCreated,
        Some(expected_tag.clone()),
        PetMood::Chill,
        now + Duration::from_millis(100),
    );
    assert_eq!(rt.motion, PetMotion::Celebrate);
    assert_eq!(
        rt.active_speech_bubble(now + Duration::from_millis(100)),
        Some(expected_tag.as_str())
    );
}

#[test]
fn cursor_chase_stops_running_after_reaching_dot_or_window_edge() {
    let mut now = Instant::now();
    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        allow_wander: true,
        ..Default::default()
    };
    let mut rt = PetRuntimeState::from_settings(&settings);
    rt.pos_norm = (0.2, 0.5);
    rt.set_cursor_chase(true, PetMood::Chill, now);

    // 1. Stationary cursor inside the safe area: pet runs to it, then settles to Idle.
    let center_dot = (640.0, 400.0);
    for _ in 0..180 {
        now += Duration::from_millis(33);
        rt.step(
            0.033,
            (1280.0, 800.0),
            1.0,
            &settings,
            PetMood::Chill,
            Some(center_dot),
            false,
            now,
        );
    }
    assert!(
        !rt.cursor_chase_moving,
        "pet should stop running once it catches the stationary laser dot"
    );
    assert_eq!(rt.motion, PetMotion::Idle);

    // 2. Stationary cursor outside safe area (window edge): pet clamps and stops running.
    let edge_dot = (0.0, 0.0);
    for _ in 0..180 {
        now += Duration::from_millis(33);
        rt.step(
            0.033,
            (1280.0, 800.0),
            1.0,
            &settings,
            PetMood::Chill,
            Some(edge_dot),
            false,
            now,
        );
    }
    assert!(
        !rt.cursor_chase_moving,
        "pet should stop running once clamped at the safe-area edge"
    );
    assert_eq!(rt.motion, PetMotion::Idle);
}

#[test]
fn floating_pet_window_geometry_aligns_pet_with_main_window() {
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    let main_win = (1280.0, 800.0);

    for scale in [1.0f32, 1.25, 1.5] {
        let geom = crate::compute_pet_floating_geometry(&rt, main_win, scale);
        assert!(geom.win_w >= geom.pet_w);
        assert!(geom.win_h >= geom.pet_h);
        assert!(
            ((geom.win_origin_x + geom.pet_local_x) - geom.pet_main_x).abs() < 0.01,
            "floating origin + local x must equal main-window pet x"
        );
        assert!(
            ((geom.win_origin_y + geom.pet_local_y) - geom.pet_main_y).abs() < 0.01,
            "floating origin + local y must equal main-window pet y"
        );
        assert!(geom.pet_local_x >= 0.0 && geom.pet_local_x + geom.pet_w <= geom.win_w);
        assert!(geom.pet_local_y >= 0.0 && geom.pet_local_y + geom.pet_h <= geom.win_h);
    }

    // Moving the pet moves the floating window origin in lockstep.
    let before = crate::compute_pet_floating_geometry(&rt, main_win, 1.0);
    rt.pos_norm = (0.85, 0.25);
    let after = crate::compute_pet_floating_geometry(&rt, main_win, 1.0);
    assert!(after.win_origin_x > before.win_origin_x);
    assert!(after.win_origin_y < before.win_origin_y);
}

#[test]
fn floating_pet_window_geometry_clamps_inside_main_window_edges() {
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.0, 0.0));
    let main_win = (1280.0, 800.0);

    for pos in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        rt.pos_norm = pos;
        for scale in [1.0f32, 1.5] {
            let geom = crate::compute_pet_floating_geometry(&rt, main_win, scale);
            assert!(
                geom.win_origin_x >= 0.0 && geom.win_origin_x + geom.win_w <= main_win.0,
                "floating window x must clamp inside main window for pos {pos:?} scale {scale}: {geom:?}"
            );
            assert!(
                geom.win_origin_y >= 0.0 && geom.win_origin_y + geom.win_h <= main_win.1,
                "floating window y must clamp inside main window for pos {pos:?} scale {scale}: {geom:?}"
            );
            assert!(
                geom.pet_local_x >= 0.0 && geom.pet_local_x + geom.pet_w <= geom.win_w,
                "pet_local_x must stay inside floating window for pos {pos:?}: {geom:?}"
            );
            assert!(
                geom.pet_local_y >= 0.0 && geom.pet_local_y + geom.pet_h <= geom.win_h,
                "pet_local_y must stay inside floating window for pos {pos:?}: {geom:?}"
            );
            assert!(((geom.win_origin_x + geom.pet_local_x) - geom.pet_main_x).abs() < 0.01);
            assert!(((geom.win_origin_y + geom.pet_local_y) - geom.pet_main_y).abs() < 0.01);
        }
    }
}

#[gpui_kit::test]
fn floating_pet_window_visibility_pauses_and_resumes_ticks(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;

    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        allow_wander: true,
        ..Default::default()
    };
    let controller =
        cx.new(|_| crate::PetController::new(settings, crate::PetGrowthSnapshot::default()));

    controller.update(cx, |ctrl, cx| {
        ctrl.trigger_stroll_now(cx);
        assert!(ctrl.effective_tick_interval().is_some());
        ctrl.set_window_visible(false, cx);
        assert!(!ctrl.is_window_visible());
        assert_eq!(ctrl.effective_tick_interval(), None);
        ctrl.set_window_visible(true, cx);
        assert!(ctrl.is_window_visible());
        assert!(ctrl.effective_tick_interval().is_some());
    });
}

#[gpui_kit::test]
fn floating_pet_tooltip_clears_when_pointer_leaves_or_dragging(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext as _, Modifiers, VisualTestContext};
    use std::rc::Rc;

    cx.update(|cx| {
        gpui_kit::init(cx);
    });

    let settings = PetSettings {
        species: PetSpecies::Cat,
        habitat: PetHabitatMode::FreeRoam,
        ..Default::default()
    };
    let controller =
        cx.new(|_| crate::PetController::new(settings, crate::PetGrowthSnapshot::default()));
    controller.update(cx, |ctrl, cx| {
        ctrl.sync_viewport((1280.0, 800.0), 1.0, cx);
    });

    let ctrl_for_win = controller.clone();
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| {
            crate::PetFloatingWindowView::new(
                ctrl_for_win,
                Rc::new(|_, _| {}),
                Rc::new(|_, _, _| None),
                cx,
            )
        });
        gpui_kit::base::Root::new(view, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    // Initially pointer is not over the floating pet: tooltip must not attach.
    vcx.read(|cx| {
        assert!(!crate::PetFloatingWindowView::should_show_tooltip(
            controller.read(cx)
        ));
    });

    let hit_bounds = vcx
        .debug_bounds("pet-roam-hit-box")
        .expect("pet-roam-hit-box should be laid out");

    // Moving pointer onto the pet hit box enables floating_pointer_over and tooltip.
    vcx.simulate_mouse_move(hit_bounds.center(), None, Modifiers::default());
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert!(controller.read(cx).floating_pointer_over());
        assert!(crate::PetFloatingWindowView::should_show_tooltip(
            controller.read(cx)
        ));
    });

    // Starting a drag hides the tooltip even while pointer stays over the pet.
    controller.update(&mut vcx, |ctrl, cx| {
        ctrl.runtime.dragging = true;
        cx.notify();
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert!(!crate::PetFloatingWindowView::should_show_tooltip(
            controller.read(cx)
        ));
    });

    // Clearing floating pointer (mouse exit / passthrough) drops the tooltip
    // even if the window's cached mouse_position has not moved outside hit_bounds.
    controller.update(&mut vcx, |ctrl, cx| {
        ctrl.runtime.dragging = false;
        ctrl.clear_floating_pointer(cx);
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert!(!controller.read(cx).floating_pointer_over());
        assert!(!crate::PetFloatingWindowView::should_show_tooltip(
            controller.read(cx)
        ));
    });
}

#[test]
fn eating_and_trick_rigs_have_smooth_continuous_curves_without_snaps() {
    assert!(
        ACTIVE_TICK_INTERVAL <= Duration::from_millis(16),
        "active pet animations must target at least 60fps"
    );

    let now = Instant::now();
    let settings = PetSettings::default();
    let mut rt = PetRuntimeState::default();
    rt.trigger_trick(PetSpecies::Cat, PetMood::OnFire, now);
    // Wall-clock progress must track real elapsed duration even with a single small dt step.
    rt.step(
        0.016,
        (1280.0, 800.0),
        1.0,
        &settings,
        PetMood::OnFire,
        None,
        false,
        now + crate::runtime::TRICK_DURATION / 2,
    );
    assert!(
        (rt.trick_progress - 0.5).abs() < 0.02,
        "trick_progress should be wall-clock anchored near 0.5, got {}",
        rt.trick_progress
    );

    let physics = PetPhysicsState::new();
    // 1. Eating curve must ease in/out smoothly with no abrupt frame-to-frame jumps.
    let mut prev_eat = evaluate_rig(
        PetSpecies::Cat,
        PetMotion::Eating,
        PetMicroAction::None,
        PetMood::Chill,
        &physics,
        0.0,
        68.0,
        false,
        Some(0.0),
        0.0,
    );
    assert!(prev_eat.paw_l_offset.1.abs() < 0.001);
    for i in 1..=100 {
        let p = i as f32 / 100.0;
        let cur = evaluate_rig(
            PetSpecies::Cat,
            PetMotion::Eating,
            PetMicroAction::None,
            PetMood::Chill,
            &physics,
            p * crate::runtime::EATING_DURATION.as_secs_f32(),
            68.0,
            false,
            Some(p),
            0.0,
        );
        assert!(
            (cur.head_offset.1 - prev_eat.head_offset.1).abs() < 0.025,
            "eating head_offset jump at p={p}"
        );
        assert!(
            (cur.paw_l_offset.1 - prev_eat.paw_l_offset.1).abs() < 0.025,
            "eating paw_l_offset jump at p={p}"
        );
        prev_eat = cur;
    }
    assert!(
        prev_eat.paw_l_offset.1.abs() < 0.001,
        "eating paws should ease back to rest at p=1.0"
    );

    // 2. Every species' Trick curve must be continuous across 0.0..=1.0 (catching snaps
    // such as Dino's old t=0.25 discontinuity or Shiba's cosine start/end jump).
    for &species in &PetSpecies::ALL_ANIMALS {
        let mut prev = evaluate_rig(
            species,
            PetMotion::Trick,
            PetMicroAction::None,
            PetMood::OnFire,
            &physics,
            0.0,
            68.0,
            false,
            None,
            0.0,
        );
        assert!(
            prev.head_tilt.abs() < 0.001 && prev.paw_r_offset.1.abs() < 0.001,
            "{species:?} trick must start smoothly from rest"
        );
        for i in 1..=100 {
            let t = i as f32 / 100.0;
            let cur = evaluate_rig(
                species,
                PetMotion::Trick,
                PetMicroAction::None,
                PetMood::OnFire,
                &physics,
                t * crate::runtime::TRICK_DURATION.as_secs_f32(),
                68.0,
                false,
                None,
                t,
            );
            assert!(
                (cur.body_offset.1 - prev.body_offset.1).abs() < 0.03,
                "{species:?} trick body_offset jump at t={t}: {} -> {}",
                prev.body_offset.1,
                cur.body_offset.1
            );
            assert!(
                (cur.head_tilt - prev.head_tilt).abs() < 0.06,
                "{species:?} trick head_tilt jump at t={t}: {} -> {}",
                prev.head_tilt,
                cur.head_tilt
            );
            assert!(
                (cur.ear_l_angle - prev.ear_l_angle).abs() < 0.05,
                "{species:?} trick ear_l_angle jump at t={t}: {} -> {}",
                prev.ear_l_angle,
                cur.ear_l_angle
            );
            assert!(
                (cur.paw_r_offset.1 - prev.paw_r_offset.1).abs() < 0.04,
                "{species:?} trick paw_r_offset jump at t={t}: {} -> {}",
                prev.paw_r_offset.1,
                cur.paw_r_offset.1
            );
            prev = cur;
        }
        assert!(
            prev.head_tilt.abs() < 0.001 && prev.paw_r_offset.1.abs() < 0.001,
            "{species:?} trick must settle smoothly back to rest at t=1.0"
        );
    }
}

#[test]
fn bond_state_respects_daily_cap_and_upgrades_tier() {
    let mut bond = PetBondState::default();
    assert_eq!(bond.tier(), PetBondTier::Acquaintance);

    let (added, upgraded) = bond.add_points(80, "2026-12-12");
    assert_eq!(added, 80);
    assert!(!upgraded);
    assert_eq!(bond.tier(), PetBondTier::Acquaintance);

    // Second add on same day is capped at remaining 40 (total 120 today), upgrading to Familiar.
    let (added2, upgraded2) = bond.add_points(90, "2026-12-12");
    assert_eq!(added2, 40);
    assert!(upgraded2);
    assert_eq!(bond.total_points, 120);
    assert_eq!(bond.tier(), PetBondTier::Familiar);

    // Same day further additions yield 0.
    assert_eq!(bond.add_points(10, "2026-12-12"), (0, false));

    // Next day resets today_points cap.
    let (added3, _) = bond.add_points(120, "2026-12-13");
    assert_eq!(added3, 120);
    assert_eq!(bond.total_points, 240);

    let (added4, upgraded4) = bond.add_points(120, "2026-12-14");
    assert_eq!(added4, 120);
    assert!(upgraded4);
    assert_eq!(bond.tier(), PetBondTier::Synced);
}

#[test]
fn daily_journal_resets_across_days() {
    let mut journal = PetDailyJournal::default();
    journal.record_commit("2026-12-12");
    journal.record_file_reviewed("2026-12-12");
    journal.record_focus_minutes(25, "2026-12-12");
    journal.record_interaction("2026-12-12");
    assert_eq!(journal.commits, 1);
    assert_eq!(journal.files_reviewed, 1);
    assert_eq!(journal.focus_minutes, 25);
    assert_eq!(journal.interactions, 1);

    journal.record_commit("2026-12-13");
    assert_eq!(journal.date, "2026-12-13");
    assert_eq!(journal.commits, 1);
    assert_eq!(journal.files_reviewed, 0);
    assert_eq!(journal.focus_minutes, 0);
    assert_eq!(journal.interactions, 0);
}

#[test]
fn focus_state_lifecycle_counts_down_pauses_and_completes() {
    let mut focus = PetFocusState::default();
    assert!(!focus.is_active());
    focus.start(25);
    assert_eq!(focus.status, PetFocusStatus::Running);
    assert_eq!(focus.formatted_remaining(), "25:00");
    assert!(!focus.tick(60.0));
    assert_eq!(focus.formatted_remaining(), "24:00");

    focus.pause();
    assert_eq!(focus.status, PetFocusStatus::Paused);
    assert!(!focus.tick(120.0));
    assert_eq!(focus.formatted_remaining(), "24:00");

    focus.resume();
    assert_eq!(focus.status, PetFocusStatus::Running);
    assert!(focus.tick(1500.0));
    assert_eq!(focus.status, PetFocusStatus::Completed);
    assert_eq!(focus.progress_ratio(), 1.0);
}

#[test]
fn v3_achievements_unlock_new_accessories_and_progress_reports_all_twelve() {
    let mut settings = PetSettings::default();
    settings.bond.total_points = 360;
    settings.bond.focus_sessions_completed = 3;
    settings.bond.conflicts_resolved = 5;
    settings.bond.reviews_completed = 5;

    let snap = compute_pet_growth(
        &PetActivitySummary::default(),
        &settings,
        date(2026, 12, 12),
    );
    assert!(
        snap.unlocked_achievements
            .contains(&PetAchievement::FocusCompanion)
    );
    assert!(
        snap.unlocked_achievements
            .contains(&PetAchievement::BondSynced)
    );
    assert!(
        snap.unlocked_achievements
            .contains(&PetAchievement::ConflictSolver)
    );
    assert!(
        snap.unlocked_achievements
            .contains(&PetAchievement::ReviewMentor)
    );
    assert!(snap.unlocked_accessories.contains(&PetAccessory::Glasses));
    assert!(snap.unlocked_accessories.contains(&PetAccessory::Bowtie));
    assert!(snap.unlocked_accessories.contains(&PetAccessory::HardHat));

    let progress = compute_achievement_progress(&PetActivitySummary::default(), &settings, &snap);
    assert_eq!(progress.len(), 12);
    assert!(progress.iter().all(|p| p.target > 0));
}

#[test]
fn legacy_v1_pet_settings_json_deserializes_with_v3_defaults() {
    let legacy = r#"{"species":"dog","nickname":"Biscuit","habitat":"docked"}"#;
    let parsed: PetSettings = serde_json::from_str(legacy).expect("legacy json should parse");
    assert_eq!(parsed.species, PetSpecies::Dog);
    assert!(parsed.typing_accompaniment);
    assert!(parsed.workspace_awareness);
    assert!(!parsed.quiet_mode);
    assert!(!parsed.reduced_motion);
    assert_eq!(parsed.bond, PetBondState::default());
    assert_eq!(parsed.journal, PetDailyJournal::default());
}

#[test]
fn typing_pulse_is_throttled_and_honors_setting_and_sleep() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::default();
    let mut settings = PetSettings::default();

    assert!(rt.notify_typing_pulse(&settings, PetMood::Chill, now));
    assert_eq!(rt.motion, PetMotion::Typing);

    // Within 250ms throttle window, duplicate pulse is ignored.
    assert!(!rt.notify_typing_pulse(&settings, PetMood::Chill, now + Duration::from_millis(100)));

    // After 250ms, pulse succeeds.
    assert!(rt.notify_typing_pulse(&settings, PetMood::Chill, now + Duration::from_millis(300)));

    // Disabled setting or Sleepy mood blocks typing pulse.
    assert!(!rt.notify_typing_pulse(&settings, PetMood::Sleepy, now + Duration::from_secs(2)));
    settings.typing_accompaniment = false;
    assert!(!rt.notify_typing_pulse(&settings, PetMood::Chill, now + Duration::from_secs(3)));
}

#[test]
fn workspace_context_dirty_backlog_cooldown_and_clean_celebration() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::default();
    let settings = PetSettings::default();

    let dirty_ctx = PetWorkspaceContext {
        repo_name: "githunk".into(),
        alert_state: PetRepoAlertState::Normal,
        conflict_count: 0,
        dirty_count: 16,
        review_viewed: 0,
        review_total: 0,
    };
    assert!(rt.sync_workspace_context(dirty_ctx.clone(), &settings, PetMood::Chill, now));
    let expected_dirty = crate::tr("pet.dirty_backlog_reminder");
    assert_eq!(rt.active_speech_bubble(now), Some(expected_dirty.as_str()));

    // Clear bubble and test 30-min cooldown suppresses re-remind on same repo.
    rt.speech_bubble = None;
    let later = now + Duration::from_secs(60);
    let mut dirty_ctx_17 = dirty_ctx;
    dirty_ctx_17.dirty_count = 17;
    assert!(rt.sync_workspace_context(dirty_ctx_17, &settings, PetMood::Chill, later));
    assert_eq!(rt.active_speech_bubble(later), None);

    // Cleaning working tree triggers clean celebration bubble.
    let clean_ctx = PetWorkspaceContext {
        repo_name: "githunk".into(),
        alert_state: PetRepoAlertState::Normal,
        conflict_count: 0,
        dirty_count: 0,
        review_viewed: 0,
        review_total: 0,
    };
    assert!(rt.sync_workspace_context(clean_ctx, &settings, PetMood::Chill, later));
    let expected_clean = crate::tr("pet.workspace_clean");
    assert_eq!(
        rt.active_speech_bubble(later),
        Some(expected_clean.as_str())
    );
}

#[test]
fn conventional_commit_prefix_and_extended_git_events_work() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::default();

    rt.trigger_commit_with_summary("fix(pet): prevent stutter", PetMood::OnFire, now);
    assert_eq!(rt.motion, PetMotion::Celebrate);
    let expected_fix = crate::tr("pet.commit.fix");
    assert_eq!(rt.active_speech_bubble(now), Some(expected_fix.as_str()));

    rt.trigger_git_event(
        PetGitEvent::ReviewSubmitted(PetReviewVerdict::Approved),
        Some(crate::tr("pet.event.review_approved").to_string()),
        PetMood::Chill,
        now + Duration::from_secs(3),
    );
    assert!(rt.show_lgtm_stamp(now + Duration::from_secs(3)));

    rt.trigger_git_event(
        PetGitEvent::TerminalCommandFinished,
        Some(crate::tr("pet.event.terminal_done").to_string()),
        PetMood::Chill,
        now + Duration::from_secs(6),
    );
    assert_eq!(rt.motion, PetMotion::Alert);
    assert_eq!(
        rt.active_bubble_action(now + Duration::from_secs(6)),
        Some(PetBubbleAction::OpenTerminal)
    );
    // An unrelated bubble replaces and clears any pending terminal action.
    rt.trigger_petted(
        "petted".to_string(),
        PetMood::Chill,
        now + Duration::from_secs(7),
    );
    assert_eq!(rt.active_bubble_action(now + Duration::from_secs(7)), None);
}
