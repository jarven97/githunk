use super::*;

#[gpui_kit::test]
fn unfocused_window_pauses_ambient_pet_ticks_except_focus_and_busy(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::AppContext as _;

    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        weather_mode: crate::PetWeatherMode::Rainy,
        allow_wander: true,
        ..Default::default()
    };
    let controller =
        cx.new(|_| crate::PetController::new(settings, crate::PetGrowthSnapshot::default()));

    controller.update(cx, |ctrl, cx| {
        assert!(ctrl.is_window_active());
        assert_eq!(
            ctrl.effective_tick_interval(),
            Some(crate::AMBIENT_FX_TICK_INTERVAL)
        );

        // Switching to another app freezes ambient rain/wander ticks to 0 FPS.
        ctrl.set_window_active(false, cx);
        assert!(!ctrl.is_window_active());
        assert_eq!(ctrl.effective_tick_interval(), None);

        // Running a focus session while unfocused still ticks at 1s.
        ctrl.start_focus_session(25, cx);
        assert_eq!(ctrl.effective_tick_interval(), Some(IDLE_TICK_INTERVAL));

        // Re-activating the window resumes normal ticks.
        ctrl.stop_focus_session(cx);
        assert_eq!(ctrl.effective_tick_interval(), None);
        ctrl.set_window_active(true, cx);
        assert_eq!(
            ctrl.effective_tick_interval(),
            Some(crate::AMBIENT_FX_TICK_INTERVAL)
        );
    });
}

#[gpui_kit::test]
fn click_and_interaction_animations_keep_ticking_when_window_unfocused(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::AppContext as _;

    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        weather_mode: crate::PetWeatherMode::Sunny,
        allow_wander: false,
        ..Default::default()
    };
    let controller =
        cx.new(|_| crate::PetController::new(settings, crate::PetGrowthSnapshot::default()));

    controller.update(cx, |ctrl, cx| {
        ctrl.set_window_active(false, cx);
        assert_eq!(ctrl.effective_tick_interval(), None);

        // Clicking the pet while unfocused must keep ticking at active FPS until settled.
        ctrl.handle_zone_click(PetTouchZone::Head, cx);
        assert_eq!(ctrl.effective_tick_interval(), Some(ACTIVE_TICK_INTERVAL));

        // Reset to a deterministic Petted reaction to verify the exact settle -> bubble -> idle cadence.
        let mut now = Instant::now();
        let settings_clone = ctrl.settings.clone();
        ctrl.runtime = PetRuntimeState::from_settings(&settings_clone);
        ctrl.runtime
            .trigger_petted("Hi!".into(), ctrl.growth.mood, now);
        assert_eq!(ctrl.effective_tick_interval(), Some(ACTIVE_TICK_INTERVAL));

        // Step past transient motion (1150ms) and spring settling, leaving only the speech bubble (2600ms).
        for _ in 0..110 {
            now += Duration::from_millis(20);
            ctrl.runtime.step(
                0.02,
                ctrl.window_size_px,
                ctrl.rem_scale,
                &settings_clone,
                ctrl.growth.mood,
                None,
                false,
                now,
            );
        }
        assert!(ctrl.runtime.speech_bubble.is_some());
        assert_eq!(
            ctrl.effective_tick_interval(),
            Some(Duration::from_millis(250))
        );

        // Once the speech bubble also expires, unfocused ticking drops back to None (0% CPU).
        now += Duration::from_secs(3);
        ctrl.runtime.step(
            0.02,
            ctrl.window_size_px,
            ctrl.rem_scale,
            &settings_clone,
            ctrl.growth.mood,
            None,
            false,
            now,
        );
        assert!(ctrl.runtime.speech_bubble.is_none());
        assert_eq!(ctrl.effective_tick_interval(), None);
    });
}

#[test]
fn random_click_interactions_vary_avoid_repeats_and_respect_habitat() {
    use crate::PetClickOutcome;
    use std::collections::HashSet;

    let win = (1280.0, 800.0);

    // 1. Docked mode: clicks produce varied outcomes, never repeat back-to-back,
    //    and never trigger FreeRoam-only actions (ToyToss / QuickStroll).
    let mut now = Instant::now();
    let mut docked = PetRuntimeState::new(PetHabitatMode::Docked, (0.5, 0.5));
    docked.set_rng_seed(0xC0FF_EE42_1234_5678);
    let mut prev = None;
    let mut docked_seen = HashSet::new();
    for _ in 0..32 {
        now += Duration::from_secs(5);
        let outcome = docked.trigger_random_click_interaction(
            PetTouchZone::Head,
            PetSpecies::Cat,
            "Meow!".into(),
            win,
            1.0,
            PetWanderZone::EdgesPreferred,
            None,
            PetMood::Chill,
            now,
        );
        assert_ne!(Some(outcome), prev, "consecutive clicks must not repeat");
        assert_ne!(outcome, PetClickOutcome::ToyToss);
        assert_ne!(outcome, PetClickOutcome::QuickStroll);
        assert_eq!(docked.habitat, PetHabitatMode::Docked);
        assert!(docked.active_speech_bubble(now).is_some());
        docked_seen.insert(outcome);
        prev = Some(outcome);
    }
    assert!(
        docked_seen.len() >= 5,
        "expected rich variety of docked click outcomes, got {docked_seen:?}"
    );

    // 2. FreeRoam mode: unlocks ToyToss and QuickStroll in the random pool.
    let mut roam = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    roam.set_rng_seed(0xA1B2_C3D4_E5F6_0718);
    let mut prev_roam = None;
    let mut roam_seen = HashSet::new();
    for _ in 0..64 {
        now += Duration::from_secs(5);
        let outcome = roam.trigger_random_click_interaction(
            PetTouchZone::Head,
            PetSpecies::Cat,
            "Meow!".into(),
            win,
            1.0,
            PetWanderZone::FullWindow,
            None,
            PetMood::Chill,
            now,
        );
        assert_ne!(Some(outcome), prev_roam);
        roam_seen.insert(outcome);
        prev_roam = Some(outcome);
    }
    assert!(
        roam_seen.contains(&PetClickOutcome::ToyToss)
            || roam_seen.contains(&PetClickOutcome::QuickStroll),
        "expected FreeRoam clicks to include ToyToss or QuickStroll, got {roam_seen:?}"
    );

    // 3. Belly/Tail first touch gives intuitive zone feedback, then varies on repeat clicks.
    let mut zone_rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    zone_rt.set_rng_seed(0x55AA_1122_3344_7788);
    assert_eq!(zone_rt.facing, PetFacing::Right);
    now += Duration::from_secs(5);
    assert_eq!(
        zone_rt.trigger_random_click_interaction(
            PetTouchZone::Belly,
            PetSpecies::Cat,
            "Meow!".into(),
            win,
            1.0,
            PetWanderZone::FullWindow,
            None,
            PetMood::Chill,
            now,
        ),
        PetClickOutcome::BellyTickle
    );
    now += Duration::from_secs(5);
    let second_belly = zone_rt.trigger_random_click_interaction(
        PetTouchZone::Belly,
        PetSpecies::Cat,
        "Meow!".into(),
        win,
        1.0,
        PetWanderZone::FullWindow,
        None,
        PetMood::Chill,
        now,
    );
    assert_ne!(second_belly, PetClickOutcome::BellyTickle);

    now += Duration::from_secs(5);
    let facing_before_tail = zone_rt.facing;
    assert_eq!(
        zone_rt.trigger_random_click_interaction(
            PetTouchZone::Tail,
            PetSpecies::Cat,
            "Meow!".into(),
            win,
            1.0,
            PetWanderZone::FullWindow,
            None,
            PetMood::Chill,
            now,
        ),
        PetClickOutcome::TailPoke
    );
    assert_ne!(zone_rt.facing, facing_before_tail);

    // 4. Rapid 3-click combo escalates to ComboDelight with rainbow burst.
    let mut combo_rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    let t0 = Instant::now();
    let _ = combo_rt.trigger_random_click_interaction(
        PetTouchZone::Head,
        PetSpecies::Cat,
        "Meow!".into(),
        win,
        1.0,
        PetWanderZone::FullWindow,
        None,
        PetMood::Chill,
        t0,
    );
    let _ = combo_rt.trigger_random_click_interaction(
        PetTouchZone::Head,
        PetSpecies::Cat,
        "Meow!".into(),
        win,
        1.0,
        PetWanderZone::FullWindow,
        None,
        PetMood::Chill,
        t0 + Duration::from_millis(180),
    );
    let third = combo_rt.trigger_random_click_interaction(
        PetTouchZone::Head,
        PetSpecies::Cat,
        "Meow!".into(),
        win,
        1.0,
        PetWanderZone::FullWindow,
        None,
        PetMood::Chill,
        t0 + Duration::from_millis(360),
    );
    assert_eq!(third, PetClickOutcome::ComboDelight);
    assert_eq!(combo_rt.motion, PetMotion::ComboDelight);
    assert!(combo_rt.is_rainbow_active(t0 + Duration::from_millis(360)));
    let expected_combo = crate::tr("pet.combo_delight");
    assert_eq!(
        combo_rt.active_speech_bubble(t0 + Duration::from_millis(360)),
        Some(expected_combo.as_str())
    );
}

#[test]
fn pet_i18n_locale_switching_and_key_parity() {
    let prev = crate::locale();
    crate::set_locale("en");
    assert_eq!(crate::tr("pet.species.cat"), "Cat");
    assert_eq!(PetSpecies::Cat.label(), "Cat");

    crate::set_locale("zh-CN");
    assert_eq!(crate::tr("pet.species.cat"), "小猫");
    assert_eq!(PetSpecies::Cat.label(), "小猫");

    crate::set_locale(&prev);

    // Verify en.yml and zh-CN.yml contain the exact same set of keys.
    let parse_keys = |src: &str| -> std::collections::BTreeSet<String> {
        src.lines()
            .filter_map(|line| {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("_version")
                {
                    None
                } else {
                    trimmed.split_once(':').map(|(k, _)| k.trim().to_string())
                }
            })
            .collect()
    };
    let en_keys = parse_keys(include_str!("../../locales/en.yml"));
    let zh_keys = parse_keys(include_str!("../../locales/zh-CN.yml"));
    assert!(!en_keys.is_empty());
    assert_eq!(
        en_keys, zh_keys,
        "pet locale keys must match between en and zh-CN"
    );
}

#[test]
fn random_outfit_never_repeats_current_and_covers_all_accessories() {
    use std::collections::HashSet;
    let mut current: Option<PetAccessory> = None;
    let mut seen = HashSet::new();
    for seed in 0..64u64 {
        let next = PetAccessory::random_other(current, seed);
        assert_ne!(
            next, current,
            "random_other must never repeat the current outfit"
        );
        seen.insert(next);
        current = next;
    }
    for acc in PetAccessory::ALL {
        assert!(
            seen.contains(&Some(acc)),
            "missing accessory {acc:?} in random outfit pool"
        );
    }
}

#[gpui_kit::test]
fn pet_controller_randomize_outfit_updates_settings_and_emits_event(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::AppContext as _;
    let settings = PetSettings {
        species: PetSpecies::Cat,
        accessory: None,
        ..Default::default()
    };
    let controller =
        cx.new(|_| crate::PetController::new(settings, crate::PetGrowthSnapshot::default()));
    let emitted = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let _sub = cx.update(|cx| {
        let emitted = emitted.clone();
        cx.subscribe(
            &controller,
            move |_, event: &crate::PetControllerEvent, _| {
                if let crate::PetControllerEvent::SettingsChanged(s) = event {
                    emitted.borrow_mut().push(s.accessory);
                }
            },
        )
    });

    let first = controller.update(cx, |ctrl, cx| ctrl.randomize_outfit(cx));
    assert!(first.is_some());
    let second = controller.update(cx, |ctrl, cx| ctrl.randomize_outfit(cx));
    assert_ne!(second, first);
    cx.run_until_parked();
    assert!(emitted.borrow().len() >= 2);
}

#[test]
fn docked_pet_wanders_in_status_bar_and_patrols_while_busy() {
    let mut now = Instant::now();
    let settings = PetSettings {
        habitat: PetHabitatMode::Docked,
        allow_wander: true,
        ..Default::default()
    };
    let mut rt = PetRuntimeState::from_settings(&settings);
    let initial_offset = rt.dock_offset_norm;

    // 1. Status bar dash moves dock_offset_norm and sets Walk motion.
    rt.trigger_status_bar_dash(PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::Walk);
    for _ in 0..25 {
        now += Duration::from_millis(32);
        rt.step(
            0.032,
            (1280.0, 800.0),
            1.0,
            &settings,
            PetMood::Chill,
            None,
            false,
            now,
        );
    }
    assert!((rt.dock_offset_norm - initial_offset).abs() > 0.15);

    // 2. Busy state patrols back and forth along the status bar instead of running in place.
    rt.sync_busy(true, Some("Fetching...".into()), PetMood::Chill, now);
    let busy_start = rt.dock_offset_norm;
    let mut moved = false;
    for _ in 0..40 {
        now += Duration::from_millis(32);
        rt.step(
            0.032,
            (1280.0, 800.0),
            1.0,
            &settings,
            PetMood::Chill,
            None,
            false,
            now,
        );
        if (rt.dock_offset_norm - busy_start).abs() > 0.2 {
            moved = true;
            break;
        }
    }
    assert!(moved, "busy docked pet should patrol across the status bar");
}

#[test]
fn free_roam_busy_pet_moves_instead_of_running_in_place() {
    let mut now = Instant::now();
    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        allow_wander: true,
        ..Default::default()
    };
    let mut rt = PetRuntimeState::from_settings(&settings);
    let start_pos = rt.pos_norm;
    rt.sync_busy(true, Some("Pushing...".into()), PetMood::Chill, now);

    for _ in 0..40 {
        now += Duration::from_millis(32);
        rt.step(
            0.032,
            (1280.0, 800.0),
            1.0,
            &settings,
            PetMood::Chill,
            None,
            false,
            now,
        );
    }
    let dist = (rt.pos_norm.0 - start_pos.0).hypot(rt.pos_norm.1 - start_pos.1);
    assert!(
        dist > 0.05,
        "busy free-roam pet should move around, dist={dist}"
    );
}

#[test]
fn perimeter_lap_runs_around_app_and_returns_to_docked() {
    let mut now = Instant::now();
    let settings = PetSettings {
        habitat: PetHabitatMode::Docked,
        allow_wander: true,
        ..Default::default()
    };
    let mut rt = PetRuntimeState::from_settings(&settings);
    rt.trigger_perimeter_lap(PetMood::Chill, now);
    assert_eq!(rt.habitat, PetHabitatMode::FreeRoam);
    assert!(rt.perimeter_lap.is_some());
    assert_eq!(rt.motion, PetMotion::Walk);

    let mut min_x = rt.pos_norm.0;
    let mut min_y = rt.pos_norm.1;
    for _ in 0..1200 {
        now += Duration::from_millis(32);
        rt.step(
            0.032,
            (1280.0, 800.0),
            1.0,
            &settings,
            PetMood::Chill,
            None,
            false,
            now,
        );
        min_x = min_x.min(rt.pos_norm.0);
        min_y = min_y.min(rt.pos_norm.1);
        if rt.perimeter_lap.is_none() {
            break;
        }
    }
    assert!(rt.perimeter_lap.is_none(), "perimeter lap should complete");
    assert_eq!(
        rt.habitat,
        PetHabitatMode::Docked,
        "docked pet should return to Docked after lap"
    );
    assert!(
        min_x < 0.1 && min_y < 0.1,
        "lap should visit top-left edge: min=({min_x}, {min_y})"
    );
}

#[test]
fn clicking_pet_stops_perimeter_lap() {
    let mut now = Instant::now();
    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        allow_wander: false,
        ..Default::default()
    };
    let mut rt = PetRuntimeState::from_settings(&settings);
    rt.trigger_perimeter_lap(PetMood::Chill, now);
    assert!(rt.perimeter_lap.is_some());

    now += Duration::from_millis(100);
    rt.step(
        0.1,
        (1280.0, 800.0),
        1.0,
        &settings,
        PetMood::Chill,
        None,
        false,
        now,
    );
    assert!(rt.perimeter_lap.is_some());

    rt.begin_roam_press((640.0, 400.0));
    let outcome = rt.finish_pointer_up((640.0, 400.0), (1280.0, 800.0), PetMood::Chill, now);
    assert_eq!(outcome, PetPointerReleaseOutcome::Clicked);
    assert!(
        rt.perimeter_lap.is_none(),
        "clicking pet must cancel active perimeter lap"
    );

    let stopped_pos = rt.pos_norm;
    now += Duration::from_millis(500);
    rt.step(
        0.5,
        (1280.0, 800.0),
        1.0,
        &settings,
        PetMood::Chill,
        None,
        false,
        now,
    );
    assert_eq!(
        rt.pos_norm, stopped_pos,
        "pet must stay stopped after lap is cancelled"
    );
}

#[test]
fn cursor_chase_cancels_perimeter_lap_and_chases_cursor() {
    let mut now = Instant::now();
    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        allow_wander: false,
        ..Default::default()
    };
    let mut rt = PetRuntimeState::from_settings(&settings);
    rt.pos_norm = (0.1, 0.9);
    rt.trigger_perimeter_lap(PetMood::Chill, now);
    assert!(rt.perimeter_lap.is_some());

    rt.set_cursor_chase(true, PetMood::Chill, now);
    assert!(
        rt.perimeter_lap.is_none(),
        "enabling cursor chase must cancel perimeter lap"
    );
    assert!(rt.cursor_chase);

    let start_pos = rt.pos_norm;
    let cursor = Some((1000.0, 180.0));
    now += Duration::from_millis(100);
    let moved = rt.step(
        0.1,
        (1280.0, 800.0),
        1.0,
        &settings,
        PetMood::Chill,
        cursor,
        false,
        now,
    );
    assert!(moved);
    assert!(rt.cursor_chase_moving);
    assert!(rt.pos_norm.0 > start_pos.0 && rt.pos_norm.1 < start_pos.1);
}

#[gpui_kit::test]
fn non_zero_spring_targets_settle_to_idle_for_cursor_focus_and_edge_perch(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::AppContext as _;

    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        weather_mode: crate::PetWeatherMode::Sunny,
        allow_wander: false,
        ..Default::default()
    };
    let controller = cx
        .new(|_| crate::PetController::new(settings.clone(), crate::PetGrowthSnapshot::default()));

    // 1. Stationary cursor near the pet (look target != 0) must settle and stop active physics.
    controller.update(cx, |ctrl, cx| {
        let mut now = Instant::now();
        let geom = crate::compute_pet_floating_geometry(
            &ctrl.runtime,
            ctrl.window_size_px,
            ctrl.rem_scale,
        );
        let near = (geom.pet_main_x + geom.pet_w + 30.0, geom.pet_main_y + 10.0);
        ctrl.handle_window_mouse_move(near, ctrl.window_size_px, cx);
        assert!(ctrl.runtime.physics.has_cursor_look_target());

        for _ in 0..80 {
            now += Duration::from_millis(20);
            ctrl.runtime.step(
                0.02,
                ctrl.window_size_px,
                ctrl.rem_scale,
                &settings,
                PetMood::Chill,
                Some(near),
                false,
                now,
            );
        }
        assert!(
            !ctrl.runtime.physics.is_animating_actively(),
            "cursor-near non-zero head springs must settle cleanly at target"
        );
        assert_eq!(ctrl.effective_tick_interval(), Some(IDLE_TICK_INTERVAL));

        // Blurring the window clears cursor attention and settles to 0 FPS (None).
        ctrl.set_window_active(false, cx);
        for _ in 0..80 {
            now += Duration::from_millis(20);
            ctrl.runtime.step(
                0.02,
                ctrl.window_size_px,
                ctrl.rem_scale,
                &settings,
                PetMood::Chill,
                None,
                false,
                now,
            );
        }
        assert!(!ctrl.runtime.physics.has_cursor_look_target());
        assert!(!ctrl.runtime.physics.is_animating_actively());
        assert_eq!(ctrl.effective_tick_interval(), None);
    });

    // 2. Focusing (non-zero head/ear targets) must settle to 1s IDLE_TICK_INTERVAL.
    controller.update(cx, |ctrl, cx| {
        ctrl.set_window_active(true, cx);
        ctrl.start_focus_session(25, cx);
        let mut now = Instant::now();
        for _ in 0..80 {
            now += Duration::from_millis(20);
            ctrl.runtime.step(
                0.02,
                ctrl.window_size_px,
                ctrl.rem_scale,
                &settings,
                PetMood::Chill,
                None,
                false,
                now,
            );
        }
        assert_eq!(ctrl.runtime.motion, PetMotion::Focusing);
        assert!(!ctrl.runtime.physics.is_animating_actively());
        assert_eq!(ctrl.effective_tick_interval(), Some(IDLE_TICK_INTERVAL));
        ctrl.set_window_active(false, cx);
        assert_eq!(ctrl.effective_tick_interval(), Some(IDLE_TICK_INTERVAL));
        ctrl.stop_focus_session(cx);
    });

    // 3. EdgePerch (non-zero head/ear targets) must settle cleanly and drop to None unfocused.
    controller.update(cx, |ctrl, cx| {
        ctrl.set_window_active(true, cx);
        ctrl.runtime.edge_perch = Some(PetFacing::Right);
        let mut now = Instant::now();
        for _ in 0..80 {
            now += Duration::from_millis(20);
            ctrl.runtime.step(
                0.02,
                ctrl.window_size_px,
                ctrl.rem_scale,
                &settings,
                PetMood::Chill,
                None,
                false,
                now,
            );
        }
        assert_eq!(ctrl.runtime.motion, PetMotion::EdgePerch);
        assert!(!ctrl.runtime.physics.is_animating_actively());
        assert_eq!(ctrl.effective_tick_interval(), Some(IDLE_TICK_INTERVAL));
        ctrl.set_window_active(false, cx);
        assert_eq!(ctrl.effective_tick_interval(), None);
    });
}

#[test]
fn floating_geometry_quantizes_origin_when_not_dragging() {
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    let main_win = (1280.0, 800.0);
    let g0 = crate::compute_pet_floating_geometry(&rt, main_win, 1.0);
    // Tiny 0.5px horizontal step while walking must keep win_origin unchanged and pet alignment exact.
    rt.pos_norm.0 += 0.5 / 1280.0;
    let g1 = crate::compute_pet_floating_geometry(&rt, main_win, 1.0);
    assert_eq!(g0.win_origin_x, g1.win_origin_x);
    assert!(((g1.win_origin_x + g1.pet_local_x) - g1.pet_main_x).abs() < 0.01);
}

#[test]
fn plan_window_mouse_move_tracks_radius_and_floating_suppression() {
    let settings = PetSettings {
        species: PetSpecies::Fox,
        habitat: PetHabitatMode::FreeRoam,
        ..Default::default()
    };
    let mut ctrl = crate::PetController::new(settings, crate::PetGrowthSnapshot::default());
    let win = (1280.0, 800.0);
    let geom = crate::compute_pet_floating_geometry(&ctrl.runtime, win, ctrl.rem_scale);

    // Near the pet: tracks cursor gaze without suppressing floating hover when unpressed.
    let near = (
        geom.pet_main_x + geom.pet_w * 0.5,
        geom.pet_main_y + geom.pet_h * 0.5,
    );
    let p_near = ctrl.plan_window_mouse_move(near, win, false);
    assert!(p_near.roaming);
    assert!(p_near.should_track);
    assert!(!p_near.suppress_floating_capture);
    assert!(!p_near.skip_floating_update);

    // Far away with button pressed: suppresses floating hover capture.
    let far = (0.0, 0.0);
    let p_pressed = ctrl.plan_window_mouse_move(far, win, true);
    assert!(p_pressed.roaming);
    assert!(!p_pressed.should_track);
    assert!(p_pressed.suppress_floating_capture);

    // Docked mode: does not roam or track.
    ctrl.runtime.habitat = PetHabitatMode::Docked;
    let p_docked = ctrl.plan_window_mouse_move(near, win, false);
    assert!(!p_docked.roaming);
    assert!(!p_docked.should_track);
}
