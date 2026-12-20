use super::*;

#[test]
fn focus_timer_ticks_suppresses_wander_and_completes_cleanly() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    let settings = PetSettings::default();
    rt.focus.start(1);
    rt.motion = rt.resolve_motion(PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::Focusing);

    let mut docked_rt = PetRuntimeState::new(PetHabitatMode::Docked, (0.5, 0.5));
    docked_rt.focus.start(25);
    docked_rt.motion = docked_rt.resolve_motion(PetMood::Chill, now);
    assert_eq!(
        docked_rt.desired_tick_interval(PetSpecies::Cat),
        Some(IDLE_TICK_INTERVAL)
    );

    // Focusing suppresses autonomous wandering even when due.
    rt.next_wander_at = Some(now);
    rt.step(
        0.1,
        (1200.0, 800.0),
        1.0,
        &settings,
        PetMood::Chill,
        None,
        false,
        now + Duration::from_millis(100),
    );
    assert!(rt.target_norm.is_none());

    // Simulate remaining seconds reaching zero.
    rt.focus.remaining_secs = 0.05;
    rt.step(
        0.1,
        (1200.0, 800.0),
        1.0,
        &settings,
        PetMood::Chill,
        None,
        false,
        now + Duration::from_millis(200),
    );
    assert_eq!(rt.focus.status, PetFocusStatus::Completed);
    assert_eq!(rt.pending_focus_completed_minutes, Some(1));
    assert_eq!(rt.motion, PetMotion::Celebrate);
}

#[test]
fn bond_progression_merges_v3_unlocks_and_synced_wags_warmer() {
    let summary = PetActivitySummary::default();
    let mut settings = PetSettings::default();
    let today = date(2026, 12, 12);

    for _ in 0..3 {
        settings.bond.record_focus_completed();
    }
    for _ in 0..5 {
        settings.bond.record_conflict_resolved();
        settings.bond.record_review_completed();
    }
    settings.bond.total_points = 360;
    assert_eq!(settings.bond.tier(), PetBondTier::Synced);

    let snap = compute_pet_growth(&summary, &settings, today);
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

    settings.merge_unlocks(&snap);
    assert!(
        settings
            .unlocked_accessories
            .contains(&PetAccessory::Glasses)
    );
    assert!(
        settings
            .unlocked_accessories
            .contains(&PetAccessory::Bowtie)
    );
    assert!(
        settings
            .unlocked_accessories
            .contains(&PetAccessory::HardHat)
    );

    let now = Instant::now();
    let mut rt_acq = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    rt_acq.physics.cursor_near = true;
    rt_acq.physics.look_x = 0.0;
    rt_acq.step(
        0.1,
        (1200.0, 800.0),
        1.0,
        &PetSettings::default(),
        PetMood::Chill,
        None,
        false,
        now,
    );

    let mut rt_synced = PetRuntimeState::from_settings(&settings);
    assert_eq!(rt_synced.bond_tier, PetBondTier::Synced);
    rt_synced.physics.cursor_near = true;
    rt_synced.physics.look_x = 0.0;
    rt_synced.step(
        0.1,
        (1200.0, 800.0),
        1.0,
        &settings,
        PetMood::Chill,
        None,
        false,
        now,
    );
    assert!(rt_synced.physics.head_tilt.value > rt_acq.physics.head_tilt.value);
}

#[test]
fn edge_perch_toy_rally_and_quiet_mode_behave_as_designed() {
    let now = Instant::now();
    let win = (1200.0, 800.0);

    // 1. Dragging close to left safe margin snaps to EdgePerch facing right, and walk clears it.
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    rt.begin_roam_press((400.0, 400.0));
    rt.update_pointer_move((44.0, 360.0), win, PetMood::Chill, now);
    let outcome = rt.finish_pointer_up((44.0, 360.0), win, PetMood::Chill, now);
    assert!(matches!(
        outcome,
        PetPointerReleaseOutcome::DroppedInWindow(_)
    ));
    assert_eq!(rt.edge_perch, Some(PetFacing::Right));
    assert_eq!(rt.motion, PetMotion::EdgePerch);
    assert_eq!(rt.facing, PetFacing::Right);

    rt.trigger_stroll_now(
        win,
        1.0,
        PetWanderZone::FullWindow,
        None,
        PetMood::Chill,
        now,
    );
    assert_eq!(rt.edge_perch, None);

    // 2. Toy rally increments count and triggers ComboDelight at 3+ hits.
    rt.throw_toy(win, 1.0, PetMood::Chill, now);
    let r1 = rt.rally_toy(
        win,
        1.0,
        "rally".into(),
        "combo".into(),
        PetMood::Chill,
        now + Duration::from_millis(200),
    );
    let r2 = rt.rally_toy(
        win,
        1.0,
        "rally".into(),
        "combo".into(),
        PetMood::Chill,
        now + Duration::from_millis(400),
    );
    let r3 = rt.rally_toy(
        win,
        1.0,
        "rally".into(),
        "combo".into(),
        PetMood::Chill,
        now + Duration::from_millis(600),
    );
    assert_eq!((r1, r2, r3), (Some(1), Some(2), Some(3)));
    assert_eq!(rt.motion, PetMotion::ComboDelight);

    // 3. Quiet mode suppresses autonomous bubbles, wandering, and weather FX tick waking.
    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        quiet_mode: true,
        weather_mode: crate::PetWeatherMode::Rainy,
        ..PetSettings::default()
    };
    let mut q_rt = PetRuntimeState::from_settings(&settings);
    assert_eq!(
        q_rt.desired_tick_interval(PetSpecies::Cat),
        Some(IDLE_TICK_INTERVAL)
    );
    q_rt.next_wander_at = Some(now);
    q_rt.trigger_git_event(
        PetGitEvent::CommitSuccess,
        Some("pushed".into()),
        PetMood::Chill,
        now,
    );
    assert_eq!(q_rt.active_speech_bubble(now), None);

    q_rt.step(
        0.1,
        win,
        1.0,
        &settings,
        PetMood::Chill,
        None,
        false,
        now + Duration::from_secs(5),
    );
    assert!(q_rt.target_norm.is_none());
}

#[test]
fn time_greeting_slot_boundaries_and_deduplication_work() {
    use crate::{PetGreetingSlot, detect_greeting_slot};

    assert_eq!(detect_greeting_slot(5, 59), None);
    assert_eq!(detect_greeting_slot(6, 0), Some(PetGreetingSlot::Morning));
    assert_eq!(detect_greeting_slot(9, 30), Some(PetGreetingSlot::Morning));
    assert_eq!(detect_greeting_slot(9, 31), None);
    assert_eq!(detect_greeting_slot(13, 29), None);
    assert_eq!(
        detect_greeting_slot(13, 30),
        Some(PetGreetingSlot::Afternoon)
    );
    assert_eq!(
        detect_greeting_slot(14, 30),
        Some(PetGreetingSlot::Afternoon)
    );
    assert_eq!(detect_greeting_slot(14, 31), None);
    assert_eq!(detect_greeting_slot(23, 29), None);
    assert_eq!(
        detect_greeting_slot(23, 30),
        Some(PetGreetingSlot::LateNight)
    );
    assert_eq!(detect_greeting_slot(0, 0), Some(PetGreetingSlot::LateNight));
    assert_eq!(detect_greeting_slot(3, 0), Some(PetGreetingSlot::LateNight));
    assert_eq!(detect_greeting_slot(3, 1), None);

    let now = Instant::now();
    let mut rt = PetRuntimeState::default();

    // First morning greeting triggers once.
    assert!(rt.maybe_trigger_time_greeting("2026-12-12", 8, 15, PetMood::Chill, now));
    let expected_morning = crate::tr("pet.greeting.morning");
    assert_eq!(
        rt.active_speech_bubble(now),
        Some(expected_morning.as_str())
    );

    // Same day + same slot is deduplicated.
    assert!(!rt.maybe_trigger_time_greeting(
        "2026-12-12",
        8,
        45,
        PetMood::Chill,
        now + Duration::from_secs(10),
    ));

    // Different slot on the same day triggers.
    assert!(rt.maybe_trigger_time_greeting(
        "2026-12-12",
        14,
        0,
        PetMood::Chill,
        now + Duration::from_secs(20),
    ));
    let expected_afternoon = crate::tr("pet.greeting.afternoon");
    assert_eq!(
        rt.active_speech_bubble(now + Duration::from_secs(20)),
        Some(expected_afternoon.as_str())
    );

    // Next day resets deduplication for Morning.
    assert!(rt.maybe_trigger_time_greeting(
        "2026-12-13",
        7,
        0,
        PetMood::Chill,
        now + Duration::from_secs(30),
    ));

    // Suppressed under quiet_mode, busy, or Sleepy/Hibernate.
    rt.quiet_mode = true;
    assert!(!rt.maybe_trigger_time_greeting(
        "2026-12-14",
        8,
        0,
        PetMood::Chill,
        now + Duration::from_secs(40),
    ));
    rt.quiet_mode = false;
    rt.is_busy = true;
    assert!(!rt.maybe_trigger_time_greeting(
        "2026-12-14",
        8,
        0,
        PetMood::Chill,
        now + Duration::from_secs(40),
    ));
    rt.is_busy = false;
    assert!(!rt.maybe_trigger_time_greeting(
        "2026-12-14",
        8,
        0,
        PetMood::Sleepy,
        now + Duration::from_secs(40),
    ));
}

#[test]
fn smart_auto_weather_reacts_to_git_events_and_triggers_rainbow() {
    use crate::{PetWeather, PetWeatherMode, RAINBOW_DURATION};

    let now = Instant::now();
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    rt.sync_weather_mode(PetWeatherMode::Auto, now);

    // MergeConflict turns Auto weather Rainy.
    rt.trigger_git_event(PetGitEvent::MergeConflict, None, PetMood::Chill, now);
    assert_eq!(rt.weather, PetWeather::Rainy);
    assert!(!rt.is_rainbow_active(now));

    // ConflictResolved clears rain to Sunny and activates rainbow.
    let resolved_at = now + Duration::from_secs(2);
    rt.trigger_git_event(
        PetGitEvent::ConflictResolved,
        None,
        PetMood::Chill,
        resolved_at,
    );
    assert_eq!(rt.weather, PetWeather::Sunny);
    assert!(rt.is_rainbow_active(resolved_at));
    assert!(!rt.is_rainbow_active(resolved_at + RAINBOW_DURATION + Duration::from_secs(1)));

    // Two consecutive OperationFailed events trigger Rainy, and PushSuccess clears it.
    let fail1 = resolved_at + Duration::from_secs(20);
    rt.trigger_git_event(PetGitEvent::OperationFailed, None, PetMood::Chill, fail1);
    assert_eq!(rt.weather, PetWeather::Sunny);
    rt.trigger_git_event(
        PetGitEvent::OperationFailed,
        None,
        PetMood::Chill,
        fail1 + Duration::from_secs(1),
    );
    assert_eq!(rt.weather, PetWeather::Rainy);

    rt.trigger_git_event(
        PetGitEvent::PushSuccess,
        None,
        PetMood::OnFire,
        fail1 + Duration::from_secs(2),
    );
    assert_eq!(rt.weather, PetWeather::Sunny);

    // Fixed weather mode ignores Auto overrides.
    let mut fixed = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    fixed.sync_weather_mode(PetWeatherMode::Snowy, now);
    fixed.trigger_git_event(PetGitEvent::MergeConflict, None, PetMood::Chill, now);
    assert_eq!(fixed.weather, PetWeather::Snowy);
    fixed.trigger_git_event(
        PetGitEvent::ConflictResolved,
        None,
        PetMood::Chill,
        resolved_at,
    );
    assert_eq!(fixed.weather, PetWeather::Snowy);

    // Weighted auto weather reflects winter snow, OnFire sun, and failure rain biases.
    let mut w_winter = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    w_winter.set_rng_seed(0x9E37_79B9_7F4A_7C15);
    let mut w_summer = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    w_summer.set_rng_seed(0x9E37_79B9_7F4A_7C15);
    let mut w_fire = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    w_fire.set_rng_seed(0x9E37_79B9_7F4A_7C15);
    let mut w_fail = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    w_fail.set_rng_seed(0x9E37_79B9_7F4A_7C15);
    w_fail.workspace.alert_state = PetRepoAlertState::Conflict;

    let mut snowy_winter = 0usize;
    let mut snowy_summer = 0usize;
    let mut sunny_on_fire = 0usize;
    let mut rainy_after_fail = 0usize;
    for _ in 0..400 {
        if w_winter.pick_weighted_auto_weather(1, PetMood::Chill, now) == PetWeather::Snowy {
            snowy_winter += 1;
        }
        if w_summer.pick_weighted_auto_weather(7, PetMood::Chill, now) == PetWeather::Snowy {
            snowy_summer += 1;
        }
        if w_fire.pick_weighted_auto_weather(7, PetMood::OnFire, now) == PetWeather::Sunny {
            sunny_on_fire += 1;
        }
        if w_fail.pick_weighted_auto_weather(7, PetMood::Chill, now) == PetWeather::Rainy {
            rainy_after_fail += 1;
        }
    }
    assert!(snowy_winter > snowy_summer);
    assert!(sunny_on_fire > 200);
    assert!(rainy_after_fail > 150);
}

#[gpui_kit::test]
fn growth_card_v3_toggles_achievement_atlas_panel(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext as _, VisualTestContext};

    cx.update(|cx| {
        gpui_kit::init(cx);
    });

    let settings = PetSettings {
        species: PetSpecies::Cat,
        ..Default::default()
    };
    let controller =
        cx.new(|_| crate::PetController::new(settings, crate::PetGrowthSnapshot::default()));

    let ctrl_for_win = controller.clone();
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| crate::PetGrowthCardView::new(ctrl_for_win, cx));
        gpui_kit::base::Root::new(view, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("activity-pet-growth-card").is_some());
    assert!(vcx.debug_bounds("activity-pet-focus-btn").is_some());
    assert!(vcx.debug_bounds("activity-pet-atlas-btn").is_some());
    assert!(vcx.debug_bounds("activity-pet-atlas-panel").is_none());

    // Clicking the atlas button expands the collapsible Achievement Atlas panel.
    let atlas_btn = vcx
        .debug_bounds("activity-pet-atlas-btn")
        .expect("atlas button should be laid out");
    vcx.simulate_click(atlas_btn.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("activity-pet-atlas-panel").is_some());
}

#[gpui_kit::test]
fn pet_growth_card_suppresses_notifications_while_hidden_and_flushes_on_show(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::AppContext as _;
    cx.update(gpui_kit::init);
    let settings = crate::PetSettings {
        species: PetSpecies::Cat,
        ..Default::default()
    };
    let controller =
        cx.new(|_| crate::PetController::new(settings, crate::PetGrowthSnapshot::default()));
    let card = cx.new(|cx| crate::PetGrowthCardView::new(controller.clone(), cx));
    let notify_count = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let notify_count_obs = notify_count.clone();
    let _sub = cx.update(|cx| {
        cx.observe(&card, move |_, _| {
            notify_count_obs.set(notify_count_obs.get() + 1);
        })
    });

    // While visible, controller updates notify the card immediately.
    cx.update(|cx| {
        controller.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    assert_eq!(notify_count.get(), 1);

    // While hidden, controller updates do not notify the card.
    cx.update(|cx| {
        card.update(cx, |card, cx| card.set_visible(false, cx));
        controller.update(cx, |_, cx| cx.notify());
        controller.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    assert_eq!(notify_count.get(), 1);

    // Becoming visible again flushes a single coalesced notification.
    cx.update(|cx| {
        card.update(cx, |card, cx| card.set_visible(true, cx));
    });
    cx.run_until_parked();
    assert_eq!(notify_count.get(), 2);

    // Toggling hidden -> visible with no intervening updates does not notify.
    cx.update(|cx| {
        card.update(cx, |card, cx| card.set_visible(false, cx));
        card.update(cx, |card, cx| card.set_visible(true, cx));
    });
    cx.run_until_parked();
    assert_eq!(notify_count.get(), 2);
}

#[gpui_kit::test]
fn floating_pet_view_skips_notifications_when_hidden_or_docked(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;
    cx.update(gpui_kit::init);
    let settings = crate::PetSettings {
        species: PetSpecies::None,
        habitat: PetHabitatMode::FreeRoam,
        ..Default::default()
    };
    let controller =
        cx.new(|_| crate::PetController::new(settings, crate::PetGrowthSnapshot::default()));
    let view = cx.new(|cx| {
        crate::PetFloatingWindowView::new(
            controller.clone(),
            std::rc::Rc::new(|_, _| {}),
            std::rc::Rc::new(|_, _, _| None),
            cx,
        )
    });
    let notify_count = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let notify_count_obs = notify_count.clone();
    let _sub = cx.update(|cx| {
        cx.observe(&view, move |_, _| {
            notify_count_obs.set(notify_count_obs.get() + 1);
        })
    });

    // Species::None -> controller updates do not trigger floating window redraws.
    cx.update(|cx| {
        controller.update(cx, |_, cx| cx.notify());
        controller.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    assert_eq!(notify_count.get(), 0);

    // Enabling a visible species in FreeRoam resumes notifications.
    cx.update(|cx| {
        controller.update(cx, |ctrl, cx| {
            ctrl.settings.species = PetSpecies::Cat;
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(notify_count.get(), 1);

    // Switching to Docked sends one final notification to clear the floating
    // canvas, then suppresses subsequent controller notifications.
    cx.update(|cx| {
        controller.update(cx, |ctrl, cx| {
            ctrl.runtime.habitat = PetHabitatMode::Docked;
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(notify_count.get(), 2);

    cx.update(|cx| {
        controller.update(cx, |_, cx| cx.notify());
        controller.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    assert_eq!(notify_count.get(), 2);
}

#[test]
fn is_visually_animating_respects_quiet_reduced_motion_and_stationary_chase() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    rt.sync_weather_mode(crate::PetWeatherMode::Rainy, now);
    assert!(rt.is_visually_animating());

    // Quiet mode and reduced motion suppress ambient weather and rainbow redraws.
    rt.quiet_mode = true;
    rt.rainbow_until = Some(now + Duration::from_secs(10));
    assert!(!rt.is_visually_animating());
    rt.quiet_mode = false;
    rt.reduced_motion = true;
    assert!(!rt.is_visually_animating());
    rt.reduced_motion = false;
    rt.rainbow_until = None;
    rt.sync_weather_mode(crate::PetWeatherMode::Sunny, now);
    assert!(!rt.is_visually_animating());

    // Stationary cursor chase does not spam redraws; moving cursor chase does.
    rt.cursor_chase = true;
    rt.cursor_chase_moving = false;
    assert!(!rt.is_visually_animating());
    rt.cursor_chase_moving = true;
    assert!(rt.is_visually_animating());
}

#[test]
fn format_pet_tooltip_handles_normal_busy_alert_and_focus_states() {
    let growth = crate::PetGrowthSnapshot {
        today_commits: 7,
        ..Default::default()
    };
    let mut rt = PetRuntimeState::default();

    let normal = crate::overlay::format_pet_tooltip("Mochi", "On Fire", &growth, &rt);
    assert!(normal.contains("Mochi · On Fire"));
    assert!(!normal.contains("Lv."));
    assert!(normal.contains("7"));

    rt.workspace.alert_state = PetRepoAlertState::Conflict;
    rt.workspace.conflict_count = 2;
    rt.focus.start(25);
    let alert_and_focus = crate::overlay::format_pet_tooltip("Mochi", "On Fire", &growth, &rt);
    assert!(alert_and_focus.contains("2"));
    assert!(alert_and_focus.contains("25:00"));
    assert!(!alert_and_focus.contains("Lv."));

    rt.busy_label = Some("Fetching…".into());
    let busy = crate::overlay::format_pet_tooltip("Mochi", "On Fire", &growth, &rt);
    assert_eq!(busy, "Mochi · Fetching…");
}

#[test]
fn pet_settings_sanitize_guards_non_finite_roam_pos_and_bond_cap() {
    let mut settings = PetSettings {
        nickname: "   1234567890123456789012345   ".into(),
        roam_pos: (f32::NAN, f32::INFINITY),
        bond: PetBondState {
            total_points: 10,
            today_points: 999,
            ..Default::default()
        },
        ..Default::default()
    };

    settings.sanitize();

    assert_eq!(
        settings.nickname.chars().count(),
        PetSettings::MAX_NICKNAME_CHARS
    );
    assert_eq!(settings.roam_pos, crate::default_roam_pos());
    assert_eq!(settings.bond.today_points, PetBondState::DAILY_BOND_CAP);
    assert_eq!(
        settings.bond.total_points,
        u64::from(PetBondState::DAILY_BOND_CAP)
    );

    settings.roam_pos = (-2.0, 3.5);
    settings.sanitize();
    assert_eq!(settings.roam_pos, (0.0, 1.0));
}

#[test]
fn edge_perch_focusing_and_docked_idle_avoid_high_frequency_ticks() {
    let now = Instant::now();
    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        weather_mode: crate::PetWeatherMode::Sunny,
        ..Default::default()
    };
    let mut rt = PetRuntimeState::from_settings(&settings);

    // EdgePerch on a sunny day stays visually idle at 1s heartbeat instead of 30fps.
    rt.edge_perch = Some(PetFacing::Right);
    rt.motion = rt.resolve_motion(PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::EdgePerch);
    assert!(!rt.is_visually_animating());
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::Cat),
        Some(IDLE_TICK_INTERVAL)
    );

    // Focusing ticks at 1s even with non-sunny weather in FreeRoam so countdown stays calm.
    rt.sync_weather_mode(crate::PetWeatherMode::Rainy, now);
    rt.focus.start(25);
    rt.motion = rt.resolve_motion(PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::Focusing);
    assert!(!rt.is_visually_animating());
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::Cat),
        Some(IDLE_TICK_INTERVAL)
    );

    // Docked mode never triggers spontaneous 60fps micro-actions while idle.
    let docked_settings = PetSettings {
        habitat: PetHabitatMode::Docked,
        ..Default::default()
    };
    let mut docked = PetRuntimeState::from_settings(&docked_settings);
    let mut t = now;
    for _ in 0..40 {
        t += Duration::from_secs(1);
        docked.step(
            1.0,
            (1280.0, 800.0),
            1.0,
            &docked_settings,
            PetMood::OnFire,
            None,
            false,
            t,
        );
        assert_eq!(docked.micro_action, PetMicroAction::None);
    }
    assert_eq!(docked.desired_tick_interval(PetSpecies::Cat), None);
}
