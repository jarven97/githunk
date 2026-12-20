use web_time::{Duration, Instant};

use chrono::NaiveDate;

use crate::painter::Affine2D;
use crate::{
    ACTIVE_TICK_INTERVAL, AMBIENT_FX_TICK_INTERVAL, BubbleHorizontalAlign, CALM_ANIM_TICK_INTERVAL,
    CURSOR_AVOID_RADIUS_PX, CURSOR_LOOK_RADIUS_PX, IDLE_TICK_INTERVAL, PetAccessory,
    PetAchievement, PetActivityDay, PetActivitySummary, PetBondState, PetBondTier, PetBubbleAction,
    PetDailyJournal, PetFacing, PetFocusState, PetFocusStatus, PetGitEvent, PetGrowthCardView,
    PetHabitatMode, PetMicroAction, PetMood, PetMotion, PetPhysicsState, PetPointerReleaseOutcome,
    PetRepoAlertState, PetReviewVerdict, PetRuntimeState, PetSettings, PetSpecies, PetStage,
    PetTouchZone, PetWanderZone, PetWorkspaceContext, Spring1D, bubble_horizontal_align,
    compute_achievement_progress, compute_pet_growth, detect_touch_zone, evaluate_rig,
};

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).expect("valid test date")
}

#[test]
fn pet_growth_tracks_streak_mood_and_achievements_without_levels() {
    let settings = PetSettings::default();
    let today = date(2026, 12, 12);
    let summary = PetActivitySummary {
        days: vec![PetActivityDay {
            date: today,
            commits: 25,
            insertions: 100,
            deletions: 10,
        }],
        ..Default::default()
    };
    let snap = compute_pet_growth(&summary, &settings, today);
    assert_eq!(snap.total_xp, 0);
    assert_eq!(snap.stage, PetStage::Baby);
    assert_eq!(snap.level, 0);
    assert_eq!(snap.next_stage_xp, None);
    assert_eq!(snap.current_streak, 1);
    assert_eq!(snap.mood, PetMood::OnFire);
    assert!(
        snap.unlocked_achievements
            .contains(&PetAchievement::FirstCommit)
    );
}

#[test]
fn weekend_streak_freeze_preserves_streak_and_prevents_sleep_penalty() {
    let mut settings = PetSettings {
        weekend_streak_freeze: true,
        ..Default::default()
    };

    // 2026-12-18 is Friday, 12-19 Sat, 12-20 Sun, 12-21 Mon
    let summary = PetActivitySummary {
        days: vec![
            PetActivityDay {
                date: date(2026, 12, 17), // Thu
                commits: 2,
                insertions: 10,
                deletions: 5,
            },
            PetActivityDay {
                date: date(2026, 12, 18), // Fri
                commits: 2,
                insertions: 10,
                deletions: 5,
            },
            PetActivityDay {
                date: date(2026, 12, 21), // Mon
                commits: 2,
                insertions: 10,
                deletions: 5,
            },
        ],
        ..Default::default()
    };

    let frozen = compute_pet_growth(&summary, &settings, date(2026, 12, 21));
    assert_eq!(frozen.current_streak, 3);
    assert_eq!(frozen.longest_streak, 3);
    assert_eq!(frozen.mood, PetMood::OnFire);

    settings.weekend_streak_freeze = false;
    let strict = compute_pet_growth(&summary, &settings, date(2026, 12, 21));
    assert_eq!(strict.current_streak, 1);
    assert_eq!(strict.longest_streak, 2);
}

#[test]
fn moods_transition_from_chill_to_sleepy_to_hibernate_without_losing_xp() {
    let settings = PetSettings {
        weekend_streak_freeze: false,
        ..Default::default()
    };

    let day0 = date(2026, 12, 12);
    let summary = PetActivitySummary {
        days: vec![PetActivityDay {
            date: day0,
            commits: 10,
            insertions: 50,
            deletions: 10,
        }],
        ..Default::default()
    };

    let chill = compute_pet_growth(&summary, &settings, date(2026, 12, 14));
    let sleepy = compute_pet_growth(&summary, &settings, date(2026, 12, 16));
    let hibernate = compute_pet_growth(&summary, &settings, date(2026, 12, 21));

    assert_eq!(chill.mood, PetMood::Chill);
    assert_eq!(sleepy.mood, PetMood::Sleepy);
    assert_eq!(hibernate.mood, PetMood::Hibernate);
    assert_eq!(chill.total_xp, sleepy.total_xp);
    assert_eq!(sleepy.total_xp, hibernate.total_xp);
}

#[test]
fn achievements_unlock_accessories_and_species_monotonically() {
    let mut settings = PetSettings::default();
    settings.unlocked_accessories.push(PetAccessory::Halo);

    let today = date(2026, 12, 30);
    let days: Vec<PetActivityDay> = (1..=30)
        .map(|d| PetActivityDay {
            date: date(2026, 12, d),
            commits: 6,
            insertions: 10,
            deletions: if d == 10 { 250 } else { 5 },
        })
        .collect();
    let summary = PetActivitySummary {
        days,
        early_bird_commits: 12,
        night_owl_commits: 11,
        max_weekly_repos: 4,
    };

    let snap = compute_pet_growth(&summary, &settings, today);
    assert_eq!(snap.stage, PetStage::Baby);
    assert_eq!(snap.level, 0);
    assert!(
        snap.unlocked_achievements
            .contains(&PetAchievement::LegendRank)
    );
    assert!(snap.unlocked_accessories.contains(&PetAccessory::CoffeeCup));
    assert!(snap.unlocked_accessories.contains(&PetAccessory::StarHat));
    assert!(snap.unlocked_accessories.contains(&PetAccessory::Scarf));
    assert!(snap.unlocked_accessories.contains(&PetAccessory::Cape));
    assert!(snap.unlocked_accessories.contains(&PetAccessory::Goggles));
    assert!(snap.unlocked_accessories.contains(&PetAccessory::Halo));
    assert!(snap.unlocked_accessories.contains(&PetAccessory::Crown));
    assert!(snap.unlocked_species.contains(&PetSpecies::Fox));
    assert!(snap.unlocked_species.contains(&PetSpecies::Shiba));
    assert!(snap.unlocked_species.contains(&PetSpecies::Dino));

    // Monotonic persistence: even if activity summary later becomes empty,
    // previously unlocked items merged into settings are never lost.
    assert!(settings.merge_unlocks(&snap));
    let empty_snap = compute_pet_growth(&PetActivitySummary::default(), &settings, today);
    assert!(
        empty_snap
            .unlocked_accessories
            .contains(&PetAccessory::Crown)
    );
    assert!(empty_snap.unlocked_species.contains(&PetSpecies::Fox));
}

#[test]
fn dock_drag_out_threshold_and_bottom_snap_docking() {
    let now = Instant::now();
    let win = (1200.0, 800.0);
    let mut rt = PetRuntimeState::default();

    // Small movement (<16px) stays docked and resolves as a click on release.
    rt.begin_docked_press((1100.0, 788.0));
    assert!(!rt.update_pointer_move((1100.0, 778.0), win, PetMood::Chill, now));
    assert_eq!(rt.habitat, PetHabitatMode::Docked);
    assert_eq!(
        rt.finish_pointer_up((1100.0, 778.0), win, PetMood::Chill, now),
        PetPointerReleaseOutcome::Clicked
    );

    // Dragging >=16px out of StatusBar undocks to FreeRoam + PickedUp.
    rt.begin_docked_press((1100.0, 788.0));
    assert!(rt.update_pointer_move((1100.0, 750.0), win, PetMood::Chill, now));
    assert_eq!(rt.habitat, PetHabitatMode::FreeRoam);
    assert_eq!(rt.motion, PetMotion::PickedUp);
    assert!(!rt.hovering_dock_zone);

    // Dropping in window persists normalized coordinates.
    let outcome = rt.finish_pointer_up((600.0, 400.0), win, PetMood::Chill, now);
    assert!(matches!(
        outcome,
        PetPointerReleaseOutcome::DroppedInWindow(_)
    ));
    assert_eq!(rt.habitat, PetHabitatMode::FreeRoam);

    // Dragging back within <36px of bottom highlights dock zone and snaps back on release.
    rt.begin_roam_press((600.0, 400.0));
    assert!(rt.update_pointer_move((600.0, 780.0), win, PetMood::Chill, now));
    assert!(rt.hovering_dock_zone);
    assert_eq!(
        rt.finish_pointer_up((600.0, 780.0), win, PetMood::Chill, now),
        PetPointerReleaseOutcome::DockedInStatusBar
    );
    assert_eq!(rt.habitat, PetHabitatMode::Docked);
    assert_eq!(rt.facing, PetFacing::Right);
}

#[test]
fn motion_priority_and_tick_intervals_follow_specification() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::default();

    // Off & idle => zero timer
    assert_eq!(rt.desired_tick_interval(PetSpecies::None), None);

    // Off & busy => active timer for minimal spinner fallback
    rt.sync_busy(true, Some("Fetching…".into()), PetMood::Sleepy, now);
    assert_eq!(rt.motion, PetMotion::Busy);
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::None),
        Some(ACTIVE_TICK_INTERVAL)
    );

    // Busy beats Celebrate
    rt.trigger_celebrate(Some("Done!".into()), PetMood::Sleepy, now);
    assert_eq!(rt.motion, PetMotion::Busy);

    // PickedUp beats Busy
    rt.dragging = true;
    assert_eq!(rt.resolve_motion(PetMood::Sleepy, now), PetMotion::PickedUp);
    rt.dragging = false;

    // Once busy ends, Celebrate takes over until expiry, then settles to Sleep at low frequency
    rt.sync_busy(false, None, PetMood::Sleepy, now);
    assert_eq!(rt.motion, PetMotion::Celebrate);
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::Cat),
        Some(ACTIVE_TICK_INTERVAL)
    );

    let mut settled = now;
    for _ in 0..160 {
        settled += Duration::from_millis(20);
        rt.step(
            0.02,
            (1200.0, 800.0),
            1.0,
            &PetSettings::default(),
            PetMood::Sleepy,
            None,
            false,
            settled,
        );
    }
    assert_eq!(rt.motion, PetMotion::Sleep);
    // While speech bubble hasn't expired, keep a lightweight timer; once expired and settled while Docked, stop ticking (0% CPU).
    assert_eq!(rt.desired_tick_interval(PetSpecies::Cat), None);
    assert!(!rt.is_visually_animating());

    // Speech bubble while Docked wakes periodically only until expiry
    rt.trigger_petted("Hi!".into(), PetMood::Chill, settled);
    assert!(rt.desired_tick_interval(PetSpecies::Cat).is_some());
    for _ in 0..160 {
        settled += Duration::from_millis(20);
        rt.step(
            0.02,
            (1200.0, 800.0),
            1.0,
            &PetSettings::default(),
            PetMood::Chill,
            None,
            false,
            settled,
        );
    }
    assert_eq!(rt.motion, PetMotion::Idle);
    assert_eq!(rt.desired_tick_interval(PetSpecies::Cat), None);
}

#[test]
fn spring_convergence_and_dt_clamping() {
    let mut s = Spring1D::new(0.0);
    s.impulse(12.0);
    for _ in 0..240 {
        s.step(1.0, 200.0, 12.0, 0.016);
        assert!(s.value.is_finite());
        assert!(s.velocity.is_finite());
    }
    assert!(s.is_settled(1.0, 0.02));

    // Extreme dt spike must stay clamped and finite
    let mut spike = Spring1D::new(0.5);
    spike.step(1.0, 220.0, 14.0, 5.0);
    assert!(spike.value.is_finite());
    assert!(spike.value > 0.0 && spike.value < 2.0);
}

#[test]
fn rig_evaluates_cleanly_for_all_species_motions_and_lods() {
    let physics = PetPhysicsState::new();
    let motions = [
        PetMotion::Idle,
        PetMotion::Sleep,
        PetMotion::Walk,
        PetMotion::Busy,
        PetMotion::PickedUp,
        PetMotion::Celebrate,
        PetMotion::Stumble,
        PetMotion::Petted,
        PetMotion::Rubbing,
        PetMotion::ComboDelight,
        PetMotion::ToyChase,
        PetMotion::LevelUp,
        PetMotion::BeachSunbathe,
        PetMotion::NightSleep,
        PetMotion::Mischief,
        PetMotion::Eating,
        PetMotion::TummyFull,
        PetMotion::Trick,
        PetMotion::BellyTickle,
        PetMotion::TailPoke,
    ];
    for &species in &PetSpecies::ALL_ANIMALS {
        for motion in motions {
            for side in [22.0f32, 68.0f32] {
                let rig = evaluate_rig(
                    species,
                    motion,
                    PetMicroAction::None,
                    PetMood::OnFire,
                    &physics,
                    1.25,
                    side,
                    false,
                    (motion == PetMotion::Eating).then_some(0.5),
                    0.5,
                );
                assert_eq!(rig.lod_mini, side <= 30.0);
                assert!(rig.body_scale.0.is_finite() && rig.body_scale.1.is_finite());
                assert!(rig.head_tilt.is_finite() && rig.tail_angle.is_finite());
                assert_eq!(rig.goggles_on_eyes, motion == PetMotion::Busy);
            }
        }
    }
}

#[test]
fn affine_hierarchy_composes_body_and_head_transforms() {
    let body = Affine2D::from_trs((0.50, 0.72), (1.0, 1.0), 0.20, (0.0, -0.05));
    let head = body.compose(Affine2D::from_trs(
        (0.50, 0.44),
        (1.0, 1.0),
        0.15,
        (0.01, 0.02),
    ));
    let pt = head.apply(0.50, 0.20);
    assert!(pt.0.is_finite() && pt.1.is_finite());
    // Head top must move upwards when body has negative y offset (-0.05) and tilt
    assert!(pt.1 < 0.20);
}

#[test]
fn cursor_look_at_and_head_rub_gesture() {
    let mut phys = PetPhysicsState::new();
    let center = (500.0, 500.0);
    let size = (68.0, 68.0);

    // Outside look radius stays centered
    assert!(!phys.update_cursor_attention(
        Some((500.0 + CURSOR_LOOK_RADIUS_PX + 30.0, 500.0)),
        center,
        size,
        false,
    ));
    phys.step_physics(0.05, false, false, 2.0, 0.0, 0.0, 0.0, 0.0);
    assert!(phys.look_x.abs() < 0.01);

    // Inside look radius pulls gaze toward cursor
    phys.update_cursor_attention(Some((560.0, 470.0)), center, size, false);
    for _ in 0..10 {
        phys.step_physics(0.03, false, false, 2.0, 0.0, 0.0, 0.0, 0.0);
    }
    assert!(phys.look_x > 0.2);

    // Once eyes converge toward a parked cursor, physics settles so we do not loop at 30fps
    for _ in 0..40 {
        phys.step_physics(0.03, false, false, 2.0, 0.0, 0.0, 0.0, 0.0);
    }
    assert!(!phys.is_animating_actively());

    // Back-and-forth horizontal stroke over pet head activates Rubbing
    let mut activated = false;
    for x in [486.0, 514.0, 486.0, 514.0] {
        activated |= phys.update_cursor_attention(Some((x, 482.0)), center, size, false);
    }
    assert!(activated || phys.is_rubbing_active());
}

#[test]
fn pet_combo_escalates_to_combo_delight() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::default();
    rt.trigger_petted("1".into(), PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::Petted);
    rt.trigger_petted("2".into(), PetMood::Chill, now + Duration::from_millis(200));
    assert_eq!(rt.motion, PetMotion::Petted);
    rt.trigger_petted("3".into(), PetMood::Chill, now + Duration::from_millis(400));
    assert_eq!(rt.motion, PetMotion::ComboDelight);
}

#[test]
fn drag_pendulum_and_drop_bounce() {
    let now = Instant::now();
    let win = (1200.0, 800.0);
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.5));
    rt.begin_roam_press((600.0, 400.0));
    assert!(rt.update_pointer_move((650.0, 400.0), win, PetMood::Chill, now));
    assert!(rt.update_pointer_move((700.0, 400.0), win, PetMood::Chill, now));
    rt.step(
        0.016,
        win,
        1.0,
        &PetSettings::default(),
        PetMood::Chill,
        None,
        false,
        now,
    );
    assert!(rt.physics.pendulum_angle.value.abs() > 0.001);

    let out = rt.finish_pointer_up((700.0, 400.0), win, PetMood::Chill, now);
    assert!(matches!(out, PetPointerReleaseOutcome::DroppedInWindow(_)));
    assert!(rt.physics.landing_dust_timer > 0.0);
}

#[test]
fn toy_throw_chase_and_catch_lifecycle() {
    let mut now = Instant::now();
    let win = (1200.0, 800.0);
    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        ..Default::default()
    };
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.2, 0.9));
    rt.throw_toy(win, 1.0, PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::ToyChase);
    assert!(rt.active_toy.is_some());

    // Step until pet reaches and catches the tossed toy
    for _ in 0..240 {
        now += Duration::from_millis(16);
        rt.step(0.016, win, 1.0, &settings, PetMood::Chill, None, false, now);
        if rt.active_toy.is_some_and(|t| t.caught) {
            break;
        }
    }
    assert!(rt.active_toy.is_some_and(|t| t.caught));
    assert_eq!(rt.motion, PetMotion::Celebrate);
}

#[test]
fn git_event_maps_to_expected_motions() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::default();
    rt.trigger_git_event(
        PetGitEvent::CommitSuccess,
        Some("ok".into()),
        PetMood::Chill,
        now,
    );
    assert_eq!(rt.motion, PetMotion::Celebrate);
    rt.trigger_git_event(PetGitEvent::PullUpdated, None, PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::Petted);
    rt.trigger_git_event(PetGitEvent::MergeConflict, None, PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::Stumble);
    rt.trigger_git_event(PetGitEvent::LevelUpOrUnlock, None, PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::LevelUp);
}

#[test]
fn speech_bubble_horizontal_alignment_avoids_edge_clipping() {
    assert_eq!(
        bubble_horizontal_align(40.0, 1000.0),
        BubbleHorizontalAlign::Left
    );
    assert_eq!(
        bubble_horizontal_align(450.0, 1000.0),
        BubbleHorizontalAlign::Center
    );
    assert_eq!(
        bubble_horizontal_align(880.0, 1000.0),
        BubbleHorizontalAlign::Right
    );
}

#[test]
fn clamped_position_and_wander_avoid_cursor_and_safe_edges() {
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (1.5, -0.5));
    rt.set_rng_seed(42);
    let win = (960.0, 640.0);
    let pet_size = (crate::ROAM_PET_BASE_W_PX, crate::ROAM_PET_BASE_H_PX);
    let (px_x, px_y) = rt.clamped_pixel_pos(win, pet_size);
    assert!(px_x >= 12.0 && px_x <= 960.0 - 12.0 - pet_size.0);
    assert!(px_y >= 44.0 && px_y <= 640.0 - 32.0 - pet_size.1);

    let cursor = (480.0, 320.0);
    for _ in 0..10 {
        if let Some(target) =
            rt.pick_wander_target(win, 1.0, PetWanderZone::FullWindow, Some(cursor))
        {
            rt.pos_norm = target;
            let (tx, ty) = rt.clamped_pixel_pos(win, pet_size);
            let center_dist =
                ((tx + pet_size.0 * 0.5) - cursor.0).hypot((ty + pet_size.1 * 0.5) - cursor.1);
            assert!(
                center_dist >= CURSOR_AVOID_RADIUS_PX - 0.5,
                "wander target {center_dist}px was too close to cursor"
            );
        }
    }
}

#[test]
fn weather_modes_and_scenes_drive_motion_and_tick_intervals() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.96));
    rt.set_rng_seed(7);

    // Fixed weather overrides and switches ambient FX tick rate when roaming
    rt.sync_weather_mode(crate::PetWeatherMode::Rainy, now);
    assert_eq!(rt.weather, crate::PetWeather::Rainy);
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::Cat),
        Some(crate::AMBIENT_FX_TICK_INTERVAL)
    );
    assert!(rt.is_visually_animating());

    // Sunny + Idle while FreeRoam drops to low-frequency scheduler heartbeat with no visual redraw
    rt.sync_weather_mode(crate::PetWeatherMode::Sunny, now);
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::Cat),
        Some(IDLE_TICK_INTERVAL)
    );
    assert!(!rt.is_visually_animating());

    // Trigger BeachSunbathe scene
    rt.trigger_scene(
        crate::PetScene::BeachSunbathe,
        Duration::from_secs(30),
        Some("Beach time".into()),
        PetMood::Chill,
        now,
    );
    assert_eq!(rt.motion, PetMotion::BeachSunbathe);
    assert_eq!(rt.weather, crate::PetWeather::Sunny);
    assert_eq!(rt.active_speech_bubble(now), Some("Beach time"));

    // Trigger NightSleep and Mischief scenes
    rt.trigger_scene(
        crate::PetScene::NightSleep,
        Duration::from_secs(40),
        None,
        PetMood::Chill,
        now,
    );
    assert_eq!(rt.motion, PetMotion::NightSleep);

    assert_eq!(AMBIENT_FX_TICK_INTERVAL, Duration::from_millis(66));
    assert_eq!(CALM_ANIM_TICK_INTERVAL, Duration::from_millis(33));

    rt.trigger_scene(
        crate::PetScene::Mischief,
        Duration::from_secs(12),
        None,
        PetMood::Chill,
        now,
    );
    assert_eq!(rt.motion, PetMotion::Mischief);
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::Cat),
        Some(CALM_ANIM_TICK_INTERVAL)
    );

    // Trigger grounded stroll clears active scene and enters Walk
    rt.trigger_stroll_now(
        (1200.0, 800.0),
        1.0,
        PetWanderZone::EdgesPreferred,
        None,
        PetMood::Chill,
        now,
    );
    assert_eq!(rt.active_scene, crate::PetScene::None);
    assert_eq!(rt.motion, PetMotion::Walk);
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::Cat),
        Some(CALM_ANIM_TICK_INTERVAL)
    );
}

#[test]
fn feed_treat_sets_eating_and_triple_feed_triggers_tummy_full() {
    let mut now = Instant::now();
    let settings = PetSettings::default();
    let mut rt = PetRuntimeState::default();

    rt.trigger_feed_treat(PetSpecies::Cat, PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::Eating);
    assert!(rt.active_treat.is_some());
    assert_eq!(rt.feed_combo_count, 1);
    let expected_feed = PetSpecies::Cat.feed_message();
    assert_eq!(rt.active_speech_bubble(now), Some(expected_feed.as_str()));

    // Step midway through eating and confirm treat progress advances cleanly
    now += Duration::from_millis(800);
    rt.step(
        0.016,
        (1280.0, 800.0),
        1.0,
        &settings,
        PetMood::Chill,
        None,
        false,
        now,
    );
    assert!(
        rt.active_treat
            .is_some_and(|t| t.progress > 0.25 && t.progress < 0.9)
    );

    // Second feed inside combo window keeps Eating; third feed triggers TummyFull
    now += Duration::from_millis(500);
    rt.trigger_feed_treat(PetSpecies::Cat, PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::Eating);
    assert_eq!(rt.feed_combo_count, 2);

    now += Duration::from_millis(400);
    rt.trigger_feed_treat(PetSpecies::Cat, PetMood::Chill, now);
    assert_eq!(rt.motion, PetMotion::TummyFull);
    assert!(rt.active_treat.is_none());
    assert_eq!(rt.feed_combo_count, 0);
    let expected_full = crate::tr("pet.feed.full");
    assert_eq!(rt.active_speech_bubble(now), Some(expected_full.as_str()));
}

#[test]
fn species_tricks_advance_progress_and_evaluate_distinct_rigs_for_all_species() {
    let mut now = Instant::now();
    let settings = PetSettings::default();

    for &species in &PetSpecies::ALL_ANIMALS {
        let mut rt = PetRuntimeState::default();
        rt.trigger_trick(species, PetMood::OnFire, now);
        assert_eq!(rt.motion, PetMotion::Trick);
        let expected_trick = species.trick_message();
        assert_eq!(rt.active_speech_bubble(now), Some(expected_trick.as_str()));

        for _ in 0..20 {
            now += Duration::from_millis(40);
            rt.step(
                0.04,
                (1280.0, 800.0),
                1.0,
                &settings,
                PetMood::OnFire,
                None,
                false,
                now,
            );
        }
        assert!(rt.trick_progress > 0.2 && rt.trick_progress <= 1.0);

        let rig = evaluate_rig(
            species,
            PetMotion::Trick,
            PetMicroAction::None,
            PetMood::OnFire,
            &rt.physics,
            rt.elapsed_secs,
            68.0,
            false,
            None,
            0.5,
        );
        assert!(rig.body_tilt.is_finite() && rig.head_tilt.is_finite());
        assert!(rig.tail_angle.is_finite());
    }
}

#[test]
fn detect_touch_zone_respects_head_belly_tail_for_both_facings() {
    assert_eq!(
        detect_touch_zone(0.5, 0.2, PetFacing::Right),
        PetTouchZone::Head
    );
    assert_eq!(
        detect_touch_zone(0.1, 0.3, PetFacing::Left),
        PetTouchZone::Head
    );

    // Facing Right: left side (< 0.30) is rear/tail; middle/front (>= 0.30) is belly
    assert_eq!(
        detect_touch_zone(0.15, 0.72, PetFacing::Right),
        PetTouchZone::Tail
    );
    assert_eq!(
        detect_touch_zone(0.55, 0.72, PetFacing::Right),
        PetTouchZone::Belly
    );

    // Facing Left: right side (> 0.70 => front_x < 0.30) is rear/tail
    assert_eq!(
        detect_touch_zone(0.85, 0.72, PetFacing::Left),
        PetTouchZone::Tail
    );
    assert_eq!(
        detect_touch_zone(0.45, 0.72, PetFacing::Left),
        PetTouchZone::Belly
    );
}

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
    let en_keys = parse_keys(include_str!("../locales/en.yml"));
    let zh_keys = parse_keys(include_str!("../locales/zh-CN.yml"));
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

#[gpui_kit::test]
fn growth_card_skips_notify_on_ambient_and_walk_ticks_when_visible(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::AppContext as _;
    use std::cell::Cell;
    use std::rc::Rc;

    let settings = PetSettings {
        habitat: PetHabitatMode::FreeRoam,
        weather_mode: crate::PetWeatherMode::Rainy,
        ..Default::default()
    };
    let controller =
        cx.new(|_| crate::PetController::new(settings, crate::PetGrowthSnapshot::default()));
    let card = cx.new(|cx| PetGrowthCardView::new(controller.clone(), cx));
    let notifications = Rc::new(Cell::new(0usize));
    let n_ref = notifications.clone();
    let _obs = cx.update(|cx| {
        cx.observe(&card, move |_, _| {
            n_ref.set(n_ref.get() + 1);
        })
    });

    // First notify establishes snapshot key.
    controller.update(cx, |ctrl, cx| {
        ctrl.runtime.anim_tick = ctrl.runtime.anim_tick.wrapping_add(1);
        cx.notify();
    });
    cx.run_until_parked();
    let after_initial = notifications.get();
    assert_eq!(after_initial, 1);

    // Subsequent ambient rain / idle ticks must NOT notify the card view.
    for _ in 0..10 {
        controller.update(cx, |ctrl, cx| {
            ctrl.runtime.anim_tick = ctrl.runtime.anim_tick.wrapping_add(1);
            ctrl.runtime.elapsed_secs += 0.066;
            cx.notify();
        });
        cx.run_until_parked();
    }
    assert_eq!(
        notifications.get(),
        after_initial,
        "ambient rain ticks must not trigger Activity card re-renders"
    );

    // Changing growth/mood DOES bump card_revision and notifies immediately.
    controller.update(cx, |ctrl, cx| {
        ctrl.set_growth(
            crate::PetGrowthSnapshot {
                today_commits: 7,
                mood: PetMood::OnFire,
                ..Default::default()
            },
            cx,
        );
    });
    cx.run_until_parked();
    assert!(notifications.get() > after_initial);
}

#[test]
fn detect_daypart_covers_all_24_hours_and_weekend_helper() {
    use crate::{PetDaypart, detect_daypart, is_weekend_weekday};
    use chrono::Weekday;

    for hour in 0..24 {
        let expected = match hour {
            6..=8 => PetDaypart::EarlyMorning,
            9..=11 => PetDaypart::MorningWork,
            12..=13 => PetDaypart::MiddayBreak,
            14..=17 => PetDaypart::AfternoonTea,
            18..=20 => PetDaypart::EveningWindDown,
            21..=22 => PetDaypart::NightCompanion,
            _ => PetDaypart::LateNight,
        };
        assert_eq!(detect_daypart(hour, 15), expected, "hour={hour}");
    }

    assert!(is_weekend_weekday(Weekday::Sat));
    assert!(is_weekend_weekday(Weekday::Sun));
    for wd in [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
    ] {
        assert!(!is_weekend_weekday(wd), "weekday={wd:?}");
    }
}

#[test]
fn routine_greeting_daypart_dedup_weekend_and_disabled_fallback() {
    let now = Instant::now();
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.8));

    // Weekday MorningWork triggers once and deduplicates within the same daypart
    assert!(rt.maybe_trigger_routine_greeting(
        "2026-12-18",
        10,
        0,
        false,
        true,
        PetMood::Chill,
        now
    ));
    let first_msg = rt.active_speech_bubble(now).unwrap().to_owned();
    assert!(!first_msg.is_empty());

    let later = now + Duration::from_secs(10);
    assert!(!rt.maybe_trigger_routine_greeting(
        "2026-12-18",
        10,
        30,
        false,
        true,
        PetMood::Chill,
        later
    ));

    // Advancing to AfternoonTea triggers a fresh greeting
    assert!(rt.maybe_trigger_routine_greeting(
        "2026-12-18",
        15,
        0,
        false,
        true,
        PetMood::Chill,
        later
    ));
    let afternoon_msg = rt.active_speech_bubble(later).unwrap().to_owned();
    assert_ne!(afternoon_msg, first_msg);

    // Weekend easter egg greeting differs from weekday morning greeting
    let mut weekend_rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.8));
    assert!(weekend_rt.maybe_trigger_routine_greeting(
        "2026-12-19",
        10,
        0,
        true,
        true,
        PetMood::Chill,
        now
    ));
    let weekend_msg = weekend_rt.active_speech_bubble(now).unwrap().to_owned();
    assert_ne!(weekend_msg, first_msg);

    // Disabled daily routine falls back to legacy 3-slot greeting (10:00 has no slot, 08:00 does)
    let mut legacy_rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.8));
    assert!(!legacy_rt.maybe_trigger_routine_greeting(
        "2026-12-18",
        10,
        0,
        false,
        false,
        PetMood::Chill,
        now
    ));
    assert!(legacy_rt.maybe_trigger_routine_greeting(
        "2026-12-18",
        8,
        0,
        false,
        false,
        PetMood::Chill,
        now
    ));
}

#[test]
fn routine_preview_trigger_toggle_busy_clear_and_tick_interval() {
    use crate::PetRoutineActivity;
    use crate::runtime::{AMBIENT_FX_TICK_INTERVAL, IDLE_TICK_INTERVAL};

    let now = Instant::now();
    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.8));

    assert!(rt.trigger_routine_preview(PetRoutineActivity::AfternoonTea, PetMood::Chill, now));
    assert_eq!(rt.active_routine, Some(PetRoutineActivity::AfternoonTea));
    assert!(rt.routine_manual);
    assert_eq!(
        rt.motion,
        PetMotion::Routine(PetRoutineActivity::AfternoonTea)
    );
    assert!(rt.active_speech_bubble(now).is_some());

    // Once the initial squish spring settles, routine ticks at AMBIENT_FX_TICK_INTERVAL
    rt.physics = PetPhysicsState::default();
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::Cat),
        Some(AMBIENT_FX_TICK_INTERVAL)
    );

    // Reduced motion or quiet mode downgrades routine tick rate to IDLE_TICK_INTERVAL
    rt.reduced_motion = true;
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::Cat),
        Some(IDLE_TICK_INTERVAL)
    );
    rt.reduced_motion = false;
    rt.quiet_mode = true;
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::Cat),
        Some(IDLE_TICK_INTERVAL)
    );
    rt.quiet_mode = false;

    // Triggering the same activity again toggles it off
    assert!(!rt.trigger_routine_preview(PetRoutineActivity::AfternoonTea, PetMood::Chill, now));
    assert_eq!(rt.active_routine, None);
    assert!(!rt.routine_manual);

    // Triggering another activity and entering busy state clears the routine
    assert!(rt.trigger_routine_preview(PetRoutineActivity::WeekendLounge, PetMood::Chill, now));
    rt.sync_busy(true, Some("Fetching".into()), PetMood::Chill, now);
    assert_eq!(rt.active_routine, None);
    assert_eq!(rt.motion, PetMotion::Busy);
}

#[test]
fn routine_auto_pick_weekend_easter_egg_and_disable_clears_auto_only() {
    use crate::{PetDaypart, PetRoutineActivity};

    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.8));
    rt.set_rng_seed(42);

    // Weekend rolls should produce WeekendLounge easter egg at least once across 32 samples
    let mut saw_weekend_egg = false;
    for _ in 0..32 {
        if rt.pick_routine_for_daypart(PetDaypart::AfternoonTea, true)
            == PetRoutineActivity::WeekendLounge
        {
            saw_weekend_egg = true;
            break;
        }
    }
    assert!(
        saw_weekend_egg,
        "weekend should trigger WeekendLounge easter egg"
    );

    // Weekday AfternoonTea always picks AfternoonTea
    assert_eq!(
        rt.pick_routine_for_daypart(PetDaypart::AfternoonTea, false),
        PetRoutineActivity::AfternoonTea
    );
    assert_eq!(
        rt.pick_routine_for_daypart(PetDaypart::EveningWindDown, false),
        PetRoutineActivity::SunsetStroll
    );
    assert_eq!(
        rt.pick_routine_for_daypart(PetDaypart::NightCompanion, false),
        PetRoutineActivity::NightLamp
    );
    assert_eq!(
        rt.pick_routine_for_daypart(PetDaypart::LateNight, false),
        PetRoutineActivity::LateNightDoze
    );

    // Disabling daily_routine_enabled clears auto routine in step(), but keeps manual preview
    let now = Instant::now();
    let mut settings = PetSettings {
        daily_routine_enabled: false,
        ..PetSettings::default()
    };

    rt.active_routine = Some(PetRoutineActivity::MorningCoffee);
    rt.routine_until = Some(now + Duration::from_secs(20));
    rt.routine_manual = false;
    rt.step(
        0.03,
        (1280.0, 800.0),
        1.0,
        &settings,
        PetMood::Chill,
        None,
        false,
        now,
    );
    assert_eq!(rt.active_routine, None);

    rt.trigger_routine_preview(PetRoutineActivity::NightLamp, PetMood::Chill, now);
    rt.step(
        0.03,
        (1280.0, 800.0),
        1.0,
        &settings,
        PetMood::Chill,
        None,
        false,
        now,
    );
    assert_eq!(rt.active_routine, Some(PetRoutineActivity::NightLamp));

    // Re-enabling does not disturb active preview
    settings.daily_routine_enabled = true;
    rt.step(
        0.03,
        (1280.0, 800.0),
        1.0,
        &settings,
        PetMood::Chill,
        None,
        false,
        now,
    );
    assert_eq!(rt.active_routine, Some(PetRoutineActivity::NightLamp));
}

#[test]
fn contextual_click_quip_and_tooltip_show_routine_state() {
    use crate::PetRoutineActivity;
    use crate::overlay::format_pet_tooltip;

    let mut rt = PetRuntimeState::new(PetHabitatMode::FreeRoam, (0.5, 0.8));
    rt.set_rng_seed(7);
    rt.sync_clock(15, 0, false);
    rt.daily_routine_enabled = true;
    for _ in 0..10 {
        let quip = rt.pick_contextual_click_quip("fallback");
        assert!(!quip.is_empty());
    }

    let now = Instant::now();
    rt.trigger_routine_preview(PetRoutineActivity::AfternoonTea, PetMood::Chill, now);
    let growth = crate::PetGrowthSnapshot {
        today_commits: 3,
        mood: PetMood::Chill,
        ..crate::PetGrowthSnapshot::default()
    };
    let tooltip = format_pet_tooltip("Mochi", "Chill", &growth, &rt);
    assert!(
        tooltip.contains(PetRoutineActivity::AfternoonTea.status_label().as_ref()),
        "tooltip should include active routine status label: {tooltip}"
    );
}

#[test]
fn evaluate_rig_supports_all_routine_activities_across_species_and_lods() {
    use crate::PetRoutineActivity;
    use crate::rig::evaluate_rig;

    let physics = PetPhysicsState::default();
    for activity in PetRoutineActivity::ALL {
        assert!(!activity.label().is_empty());
        assert!(!activity.status_label().is_empty());
        assert!(!activity.bubble_message().is_empty());

        for species in [
            PetSpecies::Cat,
            PetSpecies::Dog,
            PetSpecies::Fox,
            PetSpecies::Shiba,
            PetSpecies::Dino,
        ] {
            for size in [22.0_f32, 68.0_f32] {
                let rig = evaluate_rig(
                    species,
                    PetMotion::Routine(activity),
                    PetMicroAction::None,
                    PetMood::Chill,
                    &physics,
                    1.25,
                    size,
                    false,
                    None,
                    0.0,
                );
                assert!(rig.body_offset.0.is_finite() && rig.body_offset.1.is_finite());
                assert!(rig.body_scale.0.is_finite() && rig.body_scale.1.is_finite());
                assert!(rig.body_tilt.is_finite());
                assert!(rig.head_tilt.is_finite());
                assert_eq!(rig.lod_mini, size < 32.0);
            }
        }
    }
}

#[test]
fn pet_settings_serde_defaults_daily_routine_enabled_true() {
    let legacy: PetSettings = serde_json::from_str(r#"{"species":"cat"}"#).unwrap();
    assert!(legacy.daily_routine_enabled);

    let disabled: PetSettings =
        serde_json::from_str(r#"{"species":"cat","daily_routine_enabled":false}"#).unwrap();
    assert!(!disabled.daily_routine_enabled);
}
