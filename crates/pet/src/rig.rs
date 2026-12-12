use crate::model::{PetMood, PetSpecies};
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
