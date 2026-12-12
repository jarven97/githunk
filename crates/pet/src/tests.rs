use std::time::{Duration, Instant};

use chrono::NaiveDate;

use crate::painter::Affine2D;
use crate::{
    ACTIVE_TICK_INTERVAL, BubbleHorizontalAlign, CURSOR_AVOID_RADIUS_PX, CURSOR_LOOK_RADIUS_PX,
    IDLE_TICK_INTERVAL, PetAccessory, PetAchievement, PetActivityDay, PetActivitySummary,
    PetFacing, PetGitEvent, PetHabitatMode, PetMicroAction, PetMood, PetMotion, PetPhysicsState,
    PetPointerReleaseOutcome, PetRuntimeState, PetSettings, PetSpecies, PetStage, PetWanderZone,
    Spring1D, bubble_horizontal_align, compute_pet_growth, evaluate_rig,
};

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).expect("valid test date")
}

#[test]
fn daily_xp_is_capped_and_streak_multiplier_scales_to_1_5x() {
    let settings = PetSettings::default();
    let today = date(2026, 12, 12);
    // 25 commits on a single day should cap commit XP at 100 + 15 active bonus = 115,
    // times 1.05x for streak=1 -> floor(115 * 105 / 100) = 120.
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
    assert_eq!(snap.total_xp, 120);
    assert_eq!(snap.stage, PetStage::Baby);
    assert_eq!(snap.level, 1);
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
    assert_eq!(snap.stage, PetStage::Legend);
    assert_eq!(snap.level, 4);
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
    assert_eq!(
        rt.desired_tick_interval(PetSpecies::Cat),
        Some(IDLE_TICK_INTERVAL)
    );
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
        Some(ACTIVE_TICK_INTERVAL)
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
}
