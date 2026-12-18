use crate::model::{PetMood, PetRoutineActivity, PetSpecies};
use crate::physics::PetPhysicsState;
use crate::runtime::{PetMicroAction, PetMotion};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EyeStyle {
    Sparkle,
    HappyArc,
    Sleepy,
    Starry,
    Startled,
    Dizzy,
    Cool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouthStyle {
    CatW,
    HappySmile,
    OpenHappy,
    Yawn,
    SurprisedO,
    Sleeping,
    TongueOut,
}

/// Complete continuous hierarchical puppet pose ready for vector painting.
#[derive(Clone, Copy, Debug)]
pub struct EvaluatedRig {
    pub lod_mini: bool,
    pub curled_sleep: bool,
    pub body_offset: (f32, f32),
    pub body_scale: (f32, f32),
    pub body_tilt: f32,
    pub head_offset: (f32, f32),
    pub head_tilt: f32,
    pub ear_l_angle: f32,
    pub ear_r_angle: f32,
    pub eye_style: EyeStyle,
    pub blink: f32,
    pub look_offset: (f32, f32),
    pub blush_intensity: f32,
    pub eyebrow_lift: f32,
    pub mouth_style: MouthStyle,
    pub paw_l_offset: (f32, f32),
    pub paw_r_offset: (f32, f32),
    pub foot_l_offset: (f32, f32),
    pub foot_r_offset: (f32, f32),
    pub foot_swing: f32,
    pub tail_angle: f32,
    pub tail_curl: f32,
    pub scarf_flutter: f32,
    pub cape_billow: f32,
    pub goggles_on_eyes: bool,
    pub shadow_scale: f32,
    pub shadow_opacity: f32,
    /// Anchor coordinates in normalized [0..1] puppet space (relative to head/body transforms).
    pub anchor_head_top: (f32, f32),
    pub anchor_forehead: (f32, f32),
    pub anchor_neck: (f32, f32),
    pub anchor_paw_hold: (f32, f32),
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() <= f32::EPSILON {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn smootherstep(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_rig(
    species: PetSpecies,
    motion: PetMotion,
    micro: PetMicroAction,
    mood: PetMood,
    physics: &PetPhysicsState,
    elapsed_secs: f32,
    canvas_side_px: f32,
    thunder_cowering: bool,
    treat_progress: Option<f32>,
    trick_progress: f32,
) -> EvaluatedRig {
    let lod_mini = canvas_side_px <= 30.0;
    let breath = physics.breath_phase.sin();
    let tail_sin = physics.tail_phase.sin();
    let tail_cos = physics.tail_phase.cos();

    let mut body_offset = (0.0f32, -physics.jump_y * 0.22);
    let mut body_scale = (
        physics.squash_x.value * (1.0 + breath * 0.024),
        physics.squash_y.value * (1.0 - breath * 0.020),
    );
    let mut body_tilt = physics.pendulum_angle.value;
    let mut head_offset = (0.0f32, breath * 0.008 + physics.head_nod.value * 0.03);
    let mut head_tilt = physics.head_tilt.value;
    let mut ear_l_angle = physics.ear_l.value;
    let mut ear_r_angle = physics.ear_r.value;
    let mut eye_style = EyeStyle::Sparkle;
    let mut blink = physics.blink_amount();
    let mut look_offset = (physics.look_x * 0.015, physics.look_y * 0.012);
    let mut blush_intensity = match mood {
        PetMood::OnFire => 0.92,
        PetMood::Chill => 0.65,
        PetMood::Sleepy | PetMood::Hibernate => 0.45,
    };
    let mut eyebrow_lift = 0.0f32;
    let mut mouth_style = match species {
        PetSpecies::Cat => MouthStyle::CatW,
        PetSpecies::Dog => MouthStyle::TongueOut,
        _ => MouthStyle::HappySmile,
    };
    let mut paw_l_offset = (0.0f32, 0.0f32);
    let mut paw_r_offset = (0.0f32, 0.0f32);
    let mut foot_l_offset = (0.0f32, 0.0f32);
    let mut foot_r_offset = (0.0f32, 0.0f32);
    let mut foot_swing = 0.0f32;
    let mut tail_angle = tail_sin * 0.26;
    let tail_curl = tail_cos * 0.14;
    let mut scarf_flutter = physics.scarf_wave_phase.sin() * 0.18;
    let mut cape_billow = 0.08 + physics.scarf_wave_phase.sin().abs() * 0.14;
    let mut goggles_on_eyes = false;
    let mut curled_sleep = false;

    match motion {
        PetMotion::Idle => {
            match micro {
                PetMicroAction::Stretch => {
                    body_scale.0 *= 1.13;
                    body_scale.1 *= 0.86;
                    body_offset.1 += 0.035;
                    head_offset.1 += 0.025;
                    paw_l_offset = (-0.05, 0.04);
                    paw_r_offset = (0.06, 0.04);
                    tail_angle = 0.38;
                    eye_style = EyeStyle::HappyArc;
                }
                PetMicroAction::LickPaw => {
                    head_tilt += 0.12;
                    head_offset.1 += 0.02;
                    paw_r_offset = (-0.04, -0.10);
                    eye_style = EyeStyle::HappyArc;
                    mouth_style = MouthStyle::TongueOut;
                }
                PetMicroAction::Yawn => {
                    head_offset.1 -= 0.015;
                    eye_style = EyeStyle::Sleepy;
                    mouth_style = MouthStyle::Yawn;
                    ear_l_angle -= 0.15;
                    ear_r_angle -= 0.15;
                }
                PetMicroAction::LookAround => {
                    let s = (elapsed_secs * 3.0).sin();
                    look_offset = (s * 0.018, -0.004);
                }
                PetMicroAction::EarTwitch | PetMicroAction::None => {}
            }
            if thunder_cowering {
                body_scale = (1.12, 0.85);
                body_offset.1 += 0.03;
                head_offset.1 += 0.03;
                paw_l_offset = (-0.02, -0.12);
                paw_r_offset = (0.02, -0.12);
                eye_style = EyeStyle::Sleepy;
                mouth_style = MouthStyle::SurprisedO;
            }
        }
        PetMotion::Walk => {
            let step = (elapsed_secs * 10.5).sin();
            let hop = step.abs();
            body_offset.1 -= hop * 0.048;
            body_tilt += 0.08 + step * 0.04;
            head_offset.1 -= hop * 0.012;
            foot_swing = step * 0.65;
            foot_l_offset = (step * 0.045, -step.max(0.0) * 0.045);
            foot_r_offset = (-step * 0.045, -(-step).max(0.0) * 0.045);
            paw_l_offset = (-step * 0.035, -0.02);
            paw_r_offset = (step * 0.035, -0.02);
            tail_angle = tail_sin * 0.40;
            cape_billow = 0.42 + hop * 0.22;
            scarf_flutter = 0.35 + tail_sin * 0.25;
            mouth_style = MouthStyle::HappySmile;
        }
        PetMotion::Busy => {
            let sprint = (elapsed_secs * 17.0).sin();
            let hop = sprint.abs();
            body_offset.1 -= hop * 0.055;
            body_tilt += 0.14;
            body_scale.0 *= 1.04 + hop * 0.04;
            body_scale.1 *= 0.96 - hop * 0.03;
            foot_swing = sprint * 0.95;
            foot_l_offset = (sprint * 0.06, -sprint.max(0.0) * 0.055);
            foot_r_offset = (-sprint * 0.06, -(-sprint).max(0.0) * 0.055);
            paw_l_offset = (-sprint * 0.045, -0.03);
            paw_r_offset = (sprint * 0.045, -0.03);
            tail_angle = tail_sin * 0.48 - 0.15;
            cape_billow = 0.72 + hop * 0.25;
            scarf_flutter = 0.65 + sprint * 0.25;
            goggles_on_eyes = true;
            mouth_style = MouthStyle::OpenHappy;
            eyebrow_lift = -0.15;
        }
        PetMotion::ToyChase => {
            let sprint = (elapsed_secs * 18.0).sin();
            let hop = sprint.abs();
            body_offset.1 -= hop * 0.06;
            body_tilt += 0.13;
            foot_swing = sprint * 0.92;
            foot_l_offset = (sprint * 0.055, -sprint.max(0.0) * 0.055);
            foot_r_offset = (-sprint * 0.055, -(-sprint).max(0.0) * 0.055);
            paw_l_offset = (0.04, -0.05);
            paw_r_offset = (0.05, -0.05);
            eye_style = EyeStyle::Starry;
            mouth_style = MouthStyle::OpenHappy;
            blush_intensity = 0.95;
            tail_angle = tail_sin * 0.55;
            cape_billow = 0.65;
        }
        PetMotion::Sleep | PetMotion::NightSleep => {
            curled_sleep = !lod_mini;
            eye_style = EyeStyle::Sleepy;
            mouth_style = MouthStyle::Sleeping;
            blink = 1.0;
            look_offset = (0.0, 0.0);
            body_offset.1 += if lod_mini { 0.03 } else { 0.08 };
            body_scale = (1.06 + breath * 0.032, 0.92 - breath * 0.025);
            head_offset.1 += 0.035 + breath * 0.008;
            head_tilt = 0.08;
            ear_l_angle -= 0.18;
            ear_r_angle -= 0.18;
            tail_angle = tail_sin * 0.08;
            scarf_flutter = 0.04;
            cape_billow = 0.02;
        }
        PetMotion::BeachSunbathe => {
            eye_style = EyeStyle::Cool;
            mouth_style = MouthStyle::HappySmile;
            blink = 0.0;
            look_offset = (0.0, 0.0);
            body_offset.1 += 0.04;
            head_tilt = -0.08 + breath * 0.03;
            paw_l_offset = (-0.04, -0.04);
            paw_r_offset = (0.04, -0.04);
            tail_angle = tail_sin * 0.16;
        }
        PetMotion::PickedUp => {
            let kick = (elapsed_secs * 15.0).sin();
            body_offset.1 -= 0.04;
            head_offset.1 += 0.02;
            ear_l_angle -= 0.25;
            ear_r_angle -= 0.25;
            eye_style = EyeStyle::Startled;
            mouth_style = MouthStyle::SurprisedO;
            paw_l_offset = (-0.03, 0.06);
            paw_r_offset = (0.03, 0.06);
            foot_l_offset = (kick * 0.03, 0.04 + kick * 0.025);
            foot_r_offset = (-kick * 0.03, 0.04 - kick * 0.025);
            tail_angle = -0.25 + kick * 0.12;
            eyebrow_lift = 0.25;
        }
        PetMotion::Petted => {
            eye_style = EyeStyle::HappyArc;
            mouth_style = if species == PetSpecies::Dog {
                MouthStyle::TongueOut
            } else {
                MouthStyle::CatW
            };
            blush_intensity = 1.0;
            head_offset.1 += 0.025;
            tail_angle = tail_sin * 0.45;
            paw_l_offset = (-0.02, -0.04);
            paw_r_offset = (0.02, -0.04);
        }
        PetMotion::Rubbing => {
            let sway = (elapsed_secs * 8.0).sin();
            eye_style = EyeStyle::HappyArc;
            mouth_style = MouthStyle::CatW;
            blush_intensity = 1.0;
            body_scale.0 *= 1.12;
            body_scale.1 *= 0.88;
            body_offset.1 += 0.03;
            head_tilt += sway * 0.12;
            head_offset.1 += 0.03;
            tail_angle = tail_sin * 0.50;
        }
        PetMotion::ComboDelight => {
            let bounce = (elapsed_secs * 11.0).sin();
            let hop = bounce.abs();
            eye_style = EyeStyle::Starry;
            mouth_style = MouthStyle::OpenHappy;
            blush_intensity = 1.0;
            body_offset.1 -= hop * 0.06;
            body_tilt += bounce * 0.14;
            head_tilt += bounce * 0.16;
            paw_l_offset = (-0.04, -0.10 - hop * 0.03);
            paw_r_offset = (0.04, -0.10 - hop * 0.03);
            tail_angle = tail_sin * 0.60;
            cape_billow = 0.55;
        }
        PetMotion::Celebrate | PetMotion::LevelUp => {
            let bounce = (elapsed_secs * 10.0).sin().abs();
            eye_style = if motion == PetMotion::LevelUp {
                EyeStyle::Starry
            } else {
                EyeStyle::HappyArc
            };
            mouth_style = MouthStyle::OpenHappy;
            blush_intensity = 0.96;
            body_offset.1 -= bounce * 0.05;
            paw_l_offset = (-0.04, -0.12 - bounce * 0.02);
            paw_r_offset = (0.04, -0.12 - bounce * 0.02);
            tail_angle = tail_sin * 0.55;
            cape_billow = 0.62;
            scarf_flutter = 0.45 + tail_sin * 0.25;
        }
        PetMotion::Stumble => {
            let shake = (elapsed_secs * 24.0).sin() * 0.015;
            body_offset.0 += shake;
            eye_style = if thunder_cowering {
                EyeStyle::Sleepy
            } else {
                EyeStyle::Dizzy
            };
            mouth_style = MouthStyle::SurprisedO;
            paw_l_offset = (-0.04, -0.06);
            paw_r_offset = (0.04, -0.06);
            eyebrow_lift = 0.20;
            tail_angle = -0.20;
        }
        PetMotion::Mischief => {
            let wiggle = (elapsed_secs * 7.5).sin();
            body_tilt += wiggle * 0.08;
            head_tilt -= 0.14 - wiggle * 0.05;
            eye_style = EyeStyle::Sparkle;
            mouth_style = MouthStyle::CatW;
            paw_r_offset = (0.03, -0.10 + wiggle * 0.02);
            tail_angle = tail_sin * 0.55;
            eyebrow_lift = 0.12;
        }
        PetMotion::Routine(activity) => match activity {
            PetRoutineActivity::MorningStretch => {
                let stretch = 0.5 + 0.5 * (elapsed_secs * 1.8).sin();
                body_scale.0 *= 1.06 + stretch * 0.08;
                body_scale.1 *= 0.94 - stretch * 0.06;
                body_offset.1 += 0.02 + stretch * 0.015;
                head_offset.1 += 0.015;
                paw_l_offset = (-0.05, 0.03);
                paw_r_offset = (0.06, 0.03);
                tail_angle = 0.36 + stretch * 0.10;
                eye_style = EyeStyle::HappyArc;
                mouth_style = MouthStyle::HappySmile;
            }
            PetRoutineActivity::MorningCoffee | PetRoutineActivity::AfternoonTea => {
                let sip = (elapsed_secs * 2.2).sin();
                head_offset.1 += 0.01 + sip.max(0.0) * 0.015;
                head_tilt += 0.06 * sip;
                paw_r_offset = (0.04, -0.08 + sip.max(0.0) * 0.015);
                eye_style = EyeStyle::HappyArc;
                mouth_style = MouthStyle::HappySmile;
                blush_intensity = 0.85;
                tail_angle = tail_sin * 0.22;
            }
            PetRoutineActivity::FocusedPatrol => {
                let scan = (elapsed_secs * 2.4).sin();
                head_tilt += scan * 0.12;
                look_offset = (scan * 0.018, -0.004);
                ear_l_angle += 0.14;
                ear_r_angle += 0.14;
                eye_style = EyeStyle::Sparkle;
                mouth_style = MouthStyle::CatW;
                tail_angle = tail_sin * 0.34;
            }
            PetRoutineActivity::LunchSnack => {
                let munch = (elapsed_secs * 6.5).sin();
                let pos = 0.5 + 0.5 * munch;
                body_scale.0 *= 1.0 + pos * 0.035;
                body_scale.1 *= 1.0 - pos * 0.025;
                head_offset.1 += 0.015 + pos * 0.016;
                paw_l_offset = (0.03, -0.07);
                paw_r_offset = (-0.02, -0.07);
                eye_style = EyeStyle::HappyArc;
                mouth_style = if munch > 0.2 {
                    MouthStyle::OpenHappy
                } else {
                    MouthStyle::HappySmile
                };
                blush_intensity = 0.92;
            }
            PetRoutineActivity::MiddayNap => {
                curled_sleep = !lod_mini;
                eye_style = EyeStyle::Sleepy;
                mouth_style = MouthStyle::Sleeping;
                blink = 1.0;
                look_offset = (0.0, 0.0);
                body_offset.1 += if lod_mini { 0.03 } else { 0.07 };
                body_scale = (1.06 + breath * 0.028, 0.92 - breath * 0.022);
                head_offset.1 += 0.03 + breath * 0.006;
                head_tilt = 0.08;
                ear_l_angle -= 0.16;
                ear_r_angle -= 0.16;
                tail_angle = tail_sin * 0.08;
            }
            PetRoutineActivity::SunsetStroll => {
                let sway = (elapsed_secs * 3.0).sin();
                body_offset.1 -= sway.abs() * 0.022;
                body_tilt += sway * 0.05;
                head_tilt += -0.04 + sway * 0.04;
                eye_style = EyeStyle::HappyArc;
                mouth_style = MouthStyle::HappySmile;
                blush_intensity = 0.80;
                tail_angle = tail_sin * 0.34;
            }
            PetRoutineActivity::NightLamp => {
                let calm = (elapsed_secs * 1.6).sin();
                body_offset.1 += 0.02;
                head_offset.1 += 0.015 + calm * 0.006;
                head_tilt += 0.05 + calm * 0.03;
                eye_style = EyeStyle::Sparkle;
                mouth_style = MouthStyle::HappySmile;
                paw_l_offset = (0.02, 0.0);
                paw_r_offset = (0.04, 0.0);
                tail_angle = tail_sin * 0.16;
            }
            PetRoutineActivity::LateNightDoze => {
                let nod = (elapsed_secs * 1.4).sin().max(0.0);
                eye_style = EyeStyle::Sleepy;
                mouth_style = if nod > 0.72 {
                    MouthStyle::Yawn
                } else {
                    MouthStyle::Sleeping
                };
                blink = 0.75 + nod * 0.25;
                body_offset.1 += 0.04;
                head_offset.1 += 0.025 + nod * 0.02;
                head_tilt = 0.10 + nod * 0.06;
                ear_l_angle -= 0.20;
                ear_r_angle -= 0.20;
                tail_angle = tail_sin * 0.08;
            }
            PetRoutineActivity::WeekendLounge => {
                let chill = (elapsed_secs * 2.4).sin();
                eye_style = EyeStyle::Cool;
                mouth_style = MouthStyle::HappySmile;
                blink = 0.0;
                body_offset.1 += 0.03;
                body_tilt += chill * 0.05;
                head_tilt = -0.08 + chill * 0.04;
                paw_l_offset = (-0.04, -0.04);
                paw_r_offset = (0.04, -0.04);
                blush_intensity = 0.88;
                tail_angle = tail_sin * 0.26;
            }
        },
        PetMotion::Eating => {
            let p = treat_progress.unwrap_or(0.5).clamp(0.0, 1.0);
            // Smooth anticipation while treat drops (0.0..0.22), rhythmic chewing (0.22..0.88),
            // and gentle settle back to rest (0.88..1.0) with zero abrupt pose snaps.
            let paw_env = smoothstep(0.04, 0.20, p) * (1.0 - smoothstep(0.84, 0.98, p));
            let anticipate = smoothstep(0.0, 0.12, p) * (1.0 - smoothstep(0.14, 0.26, p));
            let chew_env = smoothstep(0.18, 0.28, p) * (1.0 - smoothstep(0.82, 0.96, p));
            let chew_phase = (p - 0.20).max(0.0) * std::f32::consts::TAU * 4.5;
            let chew = chew_phase.sin();
            let chew_pos = 0.5 + 0.5 * chew;

            body_scale.0 *= 1.0 + chew_env * chew_pos * 0.045;
            body_scale.1 *= 1.0 - chew_env * chew_pos * 0.035;
            head_offset.1 += -anticipate * 0.016 + chew_env * (0.016 + chew_pos * 0.022);
            head_tilt += -anticipate * 0.07 + chew_env * chew * 0.065;
            eye_style = if p < 0.20 {
                EyeStyle::Sparkle
            } else {
                EyeStyle::HappyArc
            };
            mouth_style = if chew_env > 0.2 && chew > 0.15 {
                MouthStyle::OpenHappy
            } else {
                MouthStyle::HappySmile
            };
            blush_intensity = 0.72 + 0.24 * paw_env;
            paw_l_offset = (0.04 * paw_env, (-0.08 + chew_pos * 0.024) * paw_env);
            paw_r_offset = (-0.02 * paw_env, (-0.09 + chew_pos * 0.024) * paw_env);
            tail_angle = tail_sin * (0.28 + 0.22 * paw_env);
        }
        PetMotion::TummyFull => {
            let sway = (elapsed_secs * 2.6).sin();
            body_scale.0 *= 1.10;
            body_scale.1 *= 0.92;
            body_offset.1 += 0.03;
            body_tilt += sway * 0.05;
            head_tilt = 0.08 + sway * 0.04;
            eye_style = EyeStyle::Sleepy;
            mouth_style = MouthStyle::HappySmile;
            blush_intensity = 0.98;
            paw_l_offset = (0.02, 0.02);
            paw_r_offset = (-0.02, 0.02);
            tail_angle = tail_sin * 0.14;
        }
        PetMotion::Trick => {
            let t = trick_progress.clamp(0.0, 1.0);
            let env = smoothstep(0.0, 0.14, t) * (1.0 - smoothstep(0.86, 1.0, t));
            match species {
                PetSpecies::Cat => {
                    // Anticipation crouch -> smooth 360° backflip -> soft landing cushion
                    let crouch = smoothstep(0.0, 0.10, t) * (1.0 - smoothstep(0.10, 0.18, t));
                    let land = smoothstep(0.82, 0.90, t) * (1.0 - smoothstep(0.90, 1.0, t));
                    let flip_t = ((t - 0.12) / 0.74).clamp(0.0, 1.0);
                    let arc = (flip_t * std::f32::consts::PI).sin();
                    let flip_smooth = smootherstep(flip_t);
                    let squash = crouch * 0.08 + land * 0.07;
                    body_scale.0 *= 1.0 + squash;
                    body_scale.1 *= 1.0 - squash;
                    body_offset.1 += (crouch + land) * 0.028 - arc * 0.16;
                    body_tilt += std::f32::consts::TAU * flip_smooth;
                    eye_style = EyeStyle::Starry;
                    mouth_style = MouthStyle::OpenHappy;
                    paw_l_offset = (-0.04 * env, -0.08 * env);
                    paw_r_offset = (0.04 * env, -0.08 * env);
                    tail_angle = tail_sin * (0.28 + 0.28 * env);
                    cape_billow = 0.18 + 0.62 * arc;
                }
                PetSpecies::Dog => {
                    let hop_t = ((t - 0.08) / 0.84).clamp(0.0, 1.0);
                    let arc = (hop_t * std::f32::consts::PI).sin();
                    let wave = (t * std::f32::consts::TAU * 3.0).sin();
                    body_offset.1 -= arc * 0.09;
                    body_tilt += wave * 0.05 * env;
                    head_tilt += -0.10 * env + wave * 0.04 * env;
                    eye_style = EyeStyle::HappyArc;
                    mouth_style = MouthStyle::TongueOut;
                    paw_r_offset = (-0.03 * env, (-0.16 + wave * 0.035) * env);
                    paw_l_offset = (-0.02 * env, 0.02 * env);
                    tail_angle = (t * std::f32::consts::TAU * 4.0).sin() * 0.62 * env;
                }
                PetSpecies::Fox => {
                    let crouch = smoothstep(0.0, 0.10, t) * (1.0 - smoothstep(0.10, 0.18, t));
                    let leap_t = ((t - 0.10) / 0.80).clamp(0.0, 1.0);
                    let arc = (leap_t * std::f32::consts::PI).sin();
                    body_scale.0 *= 1.0 + crouch * 0.07;
                    body_scale.1 *= 1.0 - crouch * 0.07;
                    body_offset.1 += crouch * 0.025 - arc * 0.17;
                    body_tilt += (leap_t * std::f32::consts::TAU).sin() * 0.18 * env;
                    head_tilt += (leap_t * std::f32::consts::TAU).sin() * 0.10 * env;
                    eye_style = EyeStyle::Starry;
                    mouth_style = MouthStyle::OpenHappy;
                    paw_l_offset = (-0.05 * env, -0.07 * env);
                    paw_r_offset = (0.05 * env, -0.07 * env);
                    tail_angle = (t * std::f32::consts::TAU * 3.0).sin() * 0.72 * env;
                    cape_billow = 0.18 + 0.56 * arc;
                }
                PetSpecies::Shiba => {
                    let sway = (t * std::f32::consts::TAU * 2.0).sin();
                    body_offset.1 -= sway.abs() * 0.03 * env;
                    body_tilt += sway * 0.06 * env;
                    head_tilt += sway * 0.34 * env;
                    ear_l_angle += sway * 0.22 * env;
                    ear_r_angle -= sway * 0.22 * env;
                    eye_style = EyeStyle::HappyArc;
                    mouth_style = MouthStyle::OpenHappy;
                    tail_angle = tail_sin * (0.30 + 0.28 * env);
                }
                PetSpecies::Dino | PetSpecies::None => {
                    // Smooth charge crouch -> fire-breath roar -> settle (no pop at t=0.25)
                    let crouch = smoothstep(0.0, 0.18, t) * (1.0 - smoothstep(0.18, 0.30, t));
                    let roar = smoothstep(0.20, 0.34, t) * (1.0 - smoothstep(0.82, 0.98, t));
                    body_scale.0 *= 1.0 + crouch * 0.10 - roar * 0.03;
                    body_scale.1 *= 1.0 - crouch * 0.10 + roar * 0.04;
                    body_offset.1 += crouch * 0.035 - roar * 0.055;
                    body_tilt += -0.14 * roar;
                    head_tilt += -0.16 * roar;
                    eye_style = if roar > 0.25 {
                        EyeStyle::Starry
                    } else {
                        EyeStyle::Sparkle
                    };
                    mouth_style = if roar > 0.20 {
                        MouthStyle::OpenHappy
                    } else {
                        MouthStyle::HappySmile
                    };
                    paw_l_offset = (-0.04 * roar, -0.10 * roar);
                    paw_r_offset = (0.04 * roar, -0.10 * roar);
                    tail_angle = tail_sin * (0.28 + 0.22 * env);
                }
            }
            blush_intensity = 0.72 + 0.24 * env;
        }
        PetMotion::BellyTickle => {
            let giggle = (elapsed_secs * 18.0).sin();
            body_tilt += giggle * 0.18;
            head_tilt += -giggle * 0.14;
            body_offset.1 -= giggle.abs() * 0.03;
            eye_style = EyeStyle::HappyArc;
            mouth_style = MouthStyle::OpenHappy;
            blush_intensity = 1.0;
            paw_l_offset = (-0.05, -0.06 + giggle * 0.03);
            paw_r_offset = (0.05, -0.06 - giggle * 0.03);
            foot_l_offset = (giggle * 0.04, -0.03);
            foot_r_offset = (-giggle * 0.04, -0.03);
            tail_angle = tail_sin * 0.55;
        }
        PetMotion::TailPoke => {
            body_tilt = -0.18;
            head_tilt = 0.12;
            body_offset.1 -= 0.04;
            ear_l_angle -= 0.35;
            ear_r_angle -= 0.35;
            eye_style = EyeStyle::Startled;
            mouth_style = MouthStyle::SurprisedO;
            eyebrow_lift = 0.28;
            paw_l_offset = (-0.04, -0.08);
            paw_r_offset = (0.04, -0.08);
            tail_angle = -0.45;
        }
        PetMotion::Typing => {
            let tap = (elapsed_secs * 18.0).sin();
            body_offset.1 += 0.015;
            head_offset.1 += 0.015 + tap.abs() * 0.012;
            head_tilt += tap * 0.04;
            eye_style = EyeStyle::Sparkle;
            mouth_style = MouthStyle::HappySmile;
            paw_l_offset = (0.03, -0.06 + tap * 0.035);
            paw_r_offset = (0.05, -0.06 - tap * 0.035);
            tail_angle = tail_sin * 0.36;
        }
        PetMotion::Focusing => {
            body_offset.1 += 0.03;
            body_scale = (1.03 + breath * 0.018, 0.96 - breath * 0.016);
            head_offset.1 += 0.02 + breath * 0.005;
            head_tilt = 0.05;
            eye_style = EyeStyle::Cool;
            mouth_style = MouthStyle::HappySmile;
            paw_l_offset = (0.02, 0.01);
            paw_r_offset = (0.04, 0.01);
            tail_angle = tail_sin * 0.12;
        }
        PetMotion::EdgePerch => {
            body_tilt = 0.16;
            body_offset = (0.05, 0.01);
            head_tilt = -0.10;
            head_offset = (0.04, -0.01);
            eye_style = EyeStyle::Sparkle;
            mouth_style = MouthStyle::CatW;
            paw_l_offset = (0.04, -0.04);
            paw_r_offset = (0.06, -0.02);
            tail_angle = tail_sin * 0.28;
        }
        PetMotion::Alert => {
            let pop = (elapsed_secs * 12.0).sin().abs();
            body_offset.1 -= pop * 0.045;
            ear_l_angle += 0.32;
            ear_r_angle += 0.32;
            eye_style = EyeStyle::Startled;
            mouth_style = MouthStyle::SurprisedO;
            eyebrow_lift = 0.24;
            paw_l_offset = (-0.03, -0.09);
            paw_r_offset = (0.03, -0.09);
            tail_angle = 0.35;
        }
    }

    // Clamp extreme scale distortions so limbs never invert
    body_scale.0 = body_scale.0.clamp(0.76, 1.28);
    body_scale.1 = body_scale.1.clamp(0.76, 1.28);

    // Shadow shrinks and softens when airborne
    let lift = (physics.jump_y + (-body_offset.1).max(0.0)).clamp(0.0, 1.0);
    let shadow_scale = (1.0 - lift * 0.42).clamp(0.45, 1.15);
    let shadow_opacity = (0.20 - lift * 0.11).clamp(0.06, 0.24);

    EvaluatedRig {
        lod_mini,
        curled_sleep,
        body_offset,
        body_scale,
        body_tilt,
        head_offset,
        head_tilt,
        ear_l_angle,
        ear_r_angle,
        eye_style,
        blink,
        look_offset,
        blush_intensity,
        eyebrow_lift,
        mouth_style,
        paw_l_offset,
        paw_r_offset,
        foot_l_offset,
        foot_r_offset,
        foot_swing,
        tail_angle,
        tail_curl,
        scarf_flutter,
        cape_billow,
        goggles_on_eyes,
        shadow_scale,
        shadow_opacity,
        anchor_head_top: (0.50, 0.20),
        anchor_forehead: (0.50, 0.25),
        anchor_neck: if lod_mini { (0.50, 0.57) } else { (0.50, 0.56) },
        anchor_paw_hold: (0.74 + paw_r_offset.0, 0.65 + paw_r_offset.1),
    }
}
