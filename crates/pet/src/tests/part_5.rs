use super::*;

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
