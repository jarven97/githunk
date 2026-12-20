use std::f32::consts::TAU;

use gpui_kit::{Hsla, Window};

use crate::model::{
    PetAccessory, PetRepoAlertState, PetRoutineActivity, PetScene, PetSpecies, PetStage, PetWeather,
};
use crate::painter::{DrawCtx, PetDrawTarget, PetRenderParams, paint_standalone_toy_with_window};
use crate::rig::EvaluatedRig;
use crate::runtime::PetMotion;

fn paint_heart(
    ctx: &DrawCtx,
    target: &mut dyn PetDrawTarget,
    cx: f32,
    cy: f32,
    r: f32,
    color: Hsla,
) {
    ctx.circle(target, cx - r * 0.42, cy - r * 0.12, r * 0.48, color);
    ctx.circle(target, cx + r * 0.42, cy - r * 0.12, r * 0.48, color);
    ctx.poly(
        target,
        &[
            (cx - r * 0.86, cy + r * 0.04),
            (cx + r * 0.86, cy + r * 0.04),
            (cx, cy + r * 0.96),
        ],
        color,
    );
}

fn paint_sparkle(
    ctx: &DrawCtx,
    target: &mut dyn PetDrawTarget,
    cx: f32,
    cy: f32,
    r: f32,
    color: Hsla,
) {
    ctx.poly(
        target,
        &[
            (cx, cy - r),
            (cx + r * 0.34, cy - r * 0.34),
            (cx + r, cy),
            (cx + r * 0.34, cy + r * 0.34),
            (cx, cy + r),
            (cx - r * 0.34, cy + r * 0.34),
            (cx - r, cy),
            (cx - r * 0.34, cy - r * 0.34),
        ],
        color,
    );
}

fn paint_z_glyph(
    ctx: &DrawCtx,
    target: &mut dyn PetDrawTarget,
    cx: f32,
    cy: f32,
    s: f32,
    color: Hsla,
) {
    ctx.stroke_cubic(
        target,
        (cx - s, cy - s),
        &[
            ((cx, cy - s), (cx + s, cy - s), (cx + s, cy - s)),
            ((cx, cy), (cx - s, cy + s), (cx - s, cy + s)),
            ((cx, cy + s), (cx + s, cy + s), (cx + s, cy + s)),
        ],
        0.016,
        color,
    );
}

pub fn paint_back_stage_fx(
    ctx: &DrawCtx,
    params: &PetRenderParams,
    rig: &EvaluatedRig,
    target: &mut dyn PetDrawTarget,
) {
    if rig.lod_mini {
        return;
    }

    // Night lights-off cozy stage backdrop (soft dark moonlit halo + twinkling stars)
    if params.motion == PetMotion::NightSleep || params.scene == PetScene::NightSleep {
        ctx.raw_oval(target, 0.50, 0.56, 0.46, 0.42, ctx.col(0x0F172A, 0.44));
        ctx.raw_oval(target, 0.50, 0.58, 0.36, 0.32, ctx.col(0x1E293B, 0.30));
        ctx.raw_circle(target, 0.20, 0.20, 0.075, ctx.col(0xFDE68A, 0.92));
        ctx.raw_circle(target, 0.23, 0.175, 0.064, ctx.col(0x0F172A, 0.85));
        let tw = 0.45 + 0.45 * (params.elapsed_secs * 2.4).sin();
        paint_sparkle(ctx, target, 0.35, 0.16, 0.025, ctx.col(0xFEF08A, tw));
        paint_sparkle(ctx, target, 0.78, 0.18, 0.028, ctx.col(0xE0E7FF, 1.2 - tw));
    }

    // Beach sunbathing warm striped beach mat & gentle sun halo
    if params.motion == PetMotion::BeachSunbathe || params.scene == PetScene::BeachSunbathe {
        ctx.raw_circle(target, 0.18, 0.17, 0.12, ctx.col(0xFDE047, 0.22));
        ctx.raw_circle(target, 0.18, 0.17, 0.068, ctx.col(0xFACC15, 0.86));
        ctx.raw_oval(target, 0.50, 0.84, 0.40, 0.10, ctx.col(0xFDE68A, 0.65));
        ctx.ellipse_path(
            target,
            0.50,
            0.80,
            0.34,
            0.095,
            ctx.grad(90.0, 0x38BDF8, 0x7DD3FC, 0.88),
            Some((0.016, ctx.col(0x0284C7, 0.55))),
        );
        ctx.raw_oval(target, 0.50, 0.80, 0.12, 0.088, ctx.col(0xFFFBEB, 0.88));
    }

    // Daily routine stage backdrops
    if let PetMotion::Routine(activity) = params.motion {
        match activity {
            PetRoutineActivity::MorningStretch => {
                ctx.raw_circle(target, 0.20, 0.20, 0.13, ctx.col(0xFDE047, 0.22));
                ctx.raw_circle(target, 0.20, 0.20, 0.068, ctx.col(0xFACC15, 0.84));
            }
            PetRoutineActivity::SunsetStroll => {
                ctx.raw_oval(target, 0.50, 0.58, 0.44, 0.36, ctx.col(0xFB923C, 0.18));
                ctx.raw_circle(target, 0.78, 0.22, 0.095, ctx.col(0xF97316, 0.26));
                ctx.raw_circle(target, 0.78, 0.22, 0.056, ctx.col(0xFDBA74, 0.82));
            }
            PetRoutineActivity::NightLamp => {
                let glow = 0.22 + 0.06 * (params.elapsed_secs * 2.2).sin();
                ctx.raw_oval(target, 0.52, 0.56, 0.44, 0.38, ctx.col(0x1E293B, 0.30));
                ctx.raw_circle(target, 0.76, 0.34, 0.18, ctx.col(0xFDE047, glow));
                paint_sparkle(ctx, target, 0.20, 0.18, 0.024, ctx.col(0xFEF08A, 0.82));
            }
            PetRoutineActivity::MiddayNap => {
                ctx.raw_oval(target, 0.50, 0.82, 0.34, 0.09, ctx.col(0xBFDBFE, 0.60));
                ctx.raw_oval(target, 0.50, 0.81, 0.26, 0.065, ctx.col(0xEFF6FF, 0.75));
            }
            PetRoutineActivity::LateNightDoze => {
                ctx.raw_oval(target, 0.50, 0.56, 0.44, 0.38, ctx.col(0x0F172A, 0.34));
                ctx.raw_circle(target, 0.22, 0.20, 0.065, ctx.col(0xFDE68A, 0.88));
                ctx.raw_circle(target, 0.25, 0.175, 0.055, ctx.col(0x0F172A, 0.82));
            }
            PetRoutineActivity::WeekendLounge => {
                ctx.raw_oval(target, 0.50, 0.82, 0.38, 0.10, ctx.col(0xFBCFE8, 0.65));
                ctx.raw_oval(target, 0.50, 0.81, 0.22, 0.075, ctx.col(0xFEF08A, 0.72));
                ctx.raw_circle(target, 0.18, 0.18, 0.085, ctx.col(0xFDE047, 0.24));
                ctx.raw_circle(target, 0.18, 0.18, 0.048, ctx.col(0xFACC15, 0.85));
            }
            PetRoutineActivity::MorningCoffee
            | PetRoutineActivity::FocusedPatrol
            | PetRoutineActivity::LunchSnack
            | PetRoutineActivity::AfternoonTea => {}
        }
    }

    // Soft pastel rainbow arc easter egg (push success / storm cleared)
    if params.show_rainbow && !params.reduced_motion {
        let pulse = 0.44 + 0.12 * (params.elapsed_secs * 2.4).sin();
        let bands: [(f32, u32); 4] = [
            (0.00, 0xFDA4AF),
            (0.024, 0xFDE68A),
            (0.048, 0x86EFAC),
            (0.072, 0x93C5FD),
        ];
        for (inset, hex) in bands {
            ctx.stroke_cubic(
                target,
                (0.08 + inset, 0.56),
                &[(
                    (0.20 + inset, 0.10 + inset),
                    (0.80 - inset, 0.10 + inset),
                    (0.92 - inset, 0.56),
                )],
                0.022,
                ctx.col(hex, pulse),
            );
        }
        let tw = 0.026 + 0.008 * (params.elapsed_secs * 4.5).sin();
        paint_sparkle(ctx, target, 0.18, 0.24, tw, ctx.col(0xFEF08A, 0.85));
        paint_sparkle(ctx, target, 0.82, 0.24, tw * 0.85, ctx.col(0xE0E7FF, 0.85));
    }

    // Legend golden aura & LevelUp burst ring
    if params.motion == PetMotion::LevelUp {
        let p = (params.elapsed_secs * 2.0) % 1.0;
        ctx.raw_circle(
            target,
            0.50,
            0.52,
            0.28 + p * 0.20,
            ctx.col(0xFACC15, (1.0 - p) * 0.45),
        );
    } else if params.stage == PetStage::Legend
        && !matches!(params.motion, PetMotion::Sleep | PetMotion::NightSleep)
    {
        let pulse = 0.11 + 0.06 * (params.elapsed_secs * 3.0).sin();
        ctx.raw_circle(target, 0.50, 0.52, 0.42, ctx.col(0xFACC15, pulse));
    }

    // Soft dust puffs behind feet when walking, sprinting, or landing from drop
    if matches!(
        params.motion,
        PetMotion::Walk | PetMotion::Busy | PetMotion::ToyChase
    ) || params.physics.landing_dust_timer > 0.0
    {
        let dust_col = if params.stage == PetStage::Legend {
            ctx.col(0xFDE047, 0.55)
        } else {
            ctx.col(0xCBD5E1, 0.55)
        };
        if params.physics.landing_dust_timer > 0.0 {
            let p = 1.0 - (params.physics.landing_dust_timer / 0.45).clamp(0.0, 1.0);
            let a = (1.0 - p) * 0.65;
            let c = ctx.col(0xCBD5E1, a);
            ctx.raw_circle(
                target,
                0.30 - p * 0.12,
                0.84 - p * 0.04,
                0.042 * (1.0 - p * 0.3),
                c,
            );
            ctx.raw_circle(
                target,
                0.70 + p * 0.12,
                0.84 - p * 0.04,
                0.042 * (1.0 - p * 0.3),
                c,
            );
        } else {
            let shift = (params.elapsed_secs * 3.0) % 1.0;
            ctx.circle(
                target,
                0.22 - shift * 0.10,
                0.83,
                0.036 * (1.0 - shift * 0.4),
                dust_col,
            );
            ctx.circle(
                target,
                0.28 - shift * 0.08,
                0.80,
                0.024 * (1.0 - shift * 0.4),
                dust_col,
            );
        }
    }
}

pub fn paint_front_fx_and_weather(
    ctx: &DrawCtx,
    params: &PetRenderParams,
    rig: &EvaluatedRig,
    target: &mut dyn PetDrawTarget,
) {
    let sleeping = matches!(
        params.motion,
        PetMotion::Sleep
            | PetMotion::NightSleep
            | PetMotion::Routine(PetRoutineActivity::MiddayNap | PetRoutineActivity::LateNightDoze)
    );

    // 1. Weather particles & cozy pastel yellow umbrella (roam & preview stages)
    if params.show_weather_fx && !rig.lod_mini && !params.reduced_motion {
        match params.weather {
            PetWeather::Sunny => {
                let tw = 0.028 + 0.010 * (params.elapsed_secs * 3.5).sin();
                paint_sparkle(ctx, target, 0.16, 0.16, tw, ctx.col(0xFACC15, 0.82));
            }
            PetWeather::Rainy | PetWeather::Thunder => {
                if !sleeping && params.motion != PetMotion::BeachSunbathe {
                    // Tilt umbrella gently with body motion
                    let u_ctx = ctx.with_transform(
                        (0.52, 0.56),
                        (1.0, 1.0),
                        rig.body_tilt * 0.6,
                        (0.0, 0.0),
                    );
                    u_ctx.stroke_line(
                        target,
                        (0.64, 0.62),
                        (0.54, 0.16),
                        0.020,
                        u_ctx.col(0x64748B, 0.92),
                    );
                    u_ctx.fill_and_stroke_cubic(
                        target,
                        (0.28, 0.20),
                        &[
                            ((0.36, 0.05), (0.70, 0.05), (0.78, 0.20)),
                            ((0.68, 0.17), (0.60, 0.17), (0.53, 0.20)),
                            ((0.46, 0.17), (0.36, 0.17), (0.28, 0.20)),
                        ],
                        u_ctx.grad(180.0, 0xFDE047, 0xF59E0B, 0.92),
                        Some((0.016, u_ctx.col(0x92400E, 0.72))),
                    );
                }
                let drop_col = ctx.col(0x60A5FA, 0.78);
                for i in 0..6u32 {
                    let phase = (params.elapsed_secs * 1.9 + i as f32 * 0.23) % 1.0;
                    let rx = 0.10 + (i as f32) * 0.16;
                    let ry = 0.04 + phase * 0.84;
                    ctx.raw_line(target, (rx, ry), (rx - 0.028, ry + 0.082), 0.016, drop_col);
                    if phase > 0.85 {
                        let rp = (phase - 0.85) / 0.15;
                        ctx.raw_oval(
                            target,
                            rx - 0.02,
                            0.89,
                            0.02 + rp * 0.035,
                            0.008,
                            ctx.col(0x93C5FD, (1.0 - rp) * 0.65),
                        );
                    }
                }
                if params.weather == PetWeather::Thunder && params.lightning_flash {
                    ctx.raw_oval(target, 0.50, 0.50, 0.50, 0.50, ctx.col(0xFEF9C3, 0.36));
                    ctx.poly(
                        target,
                        &[
                            (0.24, 0.04),
                            (0.14, 0.24),
                            (0.22, 0.24),
                            (0.15, 0.42),
                            (0.30, 0.20),
                            (0.22, 0.20),
                        ],
                        ctx.col(0xFACC15, 0.98),
                    );
                }
            }
            PetWeather::Snowy => {
                for i in 0..7u32 {
                    let phase = (params.elapsed_secs * 0.55 + i as f32 * 0.19) % 1.0;
                    let sway = (phase * TAU + i as f32).sin() * 0.045;
                    let sx = (0.10 + (i as f32) * 0.135 + sway).clamp(0.04, 0.96);
                    let sy = 0.04 + phase * 0.86;
                    let r = if i % 2 == 0 { 0.024 } else { 0.017 };
                    ctx.raw_circle(target, sx, sy, r, ctx.col(0xFFFFFF, 0.92));
                    ctx.raw_circle(target, sx, sy, r * 1.45, ctx.col(0xBAE6FD, 0.35));
                }
                // Warm breath puff in cold snow!
                if !sleeping {
                    let bp = (params.elapsed_secs * 0.9) % 1.0;
                    ctx.circle(
                        target,
                        0.60 + bp * 0.08,
                        0.48 - bp * 0.04,
                        0.020 + bp * 0.018,
                        ctx.col(0xF8FAFC, (1.0 - bp) * 0.55),
                    );
                }
            }
        }
    }

    // 2. Expressive motion particles (Zzz curves, snot bubble, hearts, sparkles, sweat drop)
    match params.motion {
        PetMotion::Sleep | PetMotion::NightSleep => {
            if !rig.lod_mini {
                // Translucent highlighted sleep bubble pulsing gently with breath
                let breath = 0.5 + 0.5 * params.physics.breath_phase.sin();
                let br = 0.032 + breath * 0.026;
                let bx = 0.38;
                let by = 0.62;
                ctx.circle(target, bx, by, br, ctx.col(0xBAE6FD, 0.55));
                ctx.circle(
                    target,
                    bx - br * 0.25,
                    by - br * 0.25,
                    br * 0.28,
                    ctx.col(0xFFFFFF, 0.78),
                );

                // Floating vector Zzz curves
                let zp = (params.elapsed_secs * 0.7) % 1.0;
                paint_z_glyph(
                    ctx,
                    target,
                    0.74,
                    0.34 - zp * 0.10,
                    0.026,
                    ctx.col(0x93C5FD, (1.0 - zp * 0.4) * 0.90),
                );
                paint_z_glyph(
                    ctx,
                    target,
                    0.83,
                    0.22 - zp * 0.08,
                    0.034,
                    ctx.col(0xBAE6FD, (1.0 - zp * 0.5) * 0.85),
                );
            }
        }
        PetMotion::Petted | PetMotion::Rubbing => {
            let p = (params.elapsed_secs * 1.4) % 1.0;
            let hy = 0.18 - p * 0.10;
            paint_heart(
                ctx,
                target,
                0.82,
                hy,
                0.058,
                ctx.col(0xFB7185, 1.0 - p * 0.45),
            );
        }
        PetMotion::ComboDelight => {
            let p = (params.elapsed_secs * 1.8) % 1.0;
            paint_heart(
                ctx,
                target,
                0.20,
                0.20 - p * 0.10,
                0.056,
                ctx.col(0xFB7185, 1.0 - p * 0.4),
            );
            paint_heart(
                ctx,
                target,
                0.82,
                0.16 - p * 0.12,
                0.062,
                ctx.col(0xF43F5E, 1.0 - p * 0.4),
            );
            paint_sparkle(ctx, target, 0.50, 0.10, 0.042, ctx.col(0xFACC15, 0.95));
        }
        PetMotion::Celebrate | PetMotion::LevelUp => {
            let tw = 0.042 + 0.015 * (params.elapsed_secs * 9.0).sin();
            paint_sparkle(ctx, target, 0.16, 0.18, tw, ctx.col(0xFACC15, 0.98));
            paint_sparkle(ctx, target, 0.84, 0.16, tw * 0.9, ctx.col(0xFB7185, 0.95));
            if params.motion == PetMotion::LevelUp {
                paint_sparkle(ctx, target, 0.50, 0.08, tw * 1.1, ctx.col(0xFDE047, 0.98));
            }
        }
        PetMotion::Mischief => {
            let tw = 0.036 + 0.012 * (params.elapsed_secs * 6.0).sin();
            paint_sparkle(ctx, target, 0.84, 0.20, tw, ctx.col(0xF472B6, 0.95));
            paint_sparkle(ctx, target, 0.18, 0.24, tw * 0.8, ctx.col(0xA78BFA, 0.90));
        }
        PetMotion::Stumble => {
            let p = (params.elapsed_secs * 2.4) % 1.0;
            ctx.circle(
                target,
                0.82,
                0.20 + p * 0.08,
                0.036,
                ctx.col(0x38BDF8, 1.0 - p * 0.35),
            );
        }
        PetMotion::TummyFull => {
            let bob = (params.elapsed_secs * 3.0).sin() * 0.025;
            paint_sparkle(
                ctx,
                target,
                0.22,
                0.24 + bob,
                0.038,
                ctx.col(0xFDE047, 0.92),
            );
            paint_heart(
                ctx,
                target,
                0.80,
                0.22 - bob,
                0.048,
                ctx.col(0xFB7185, 0.88),
            );
        }
        PetMotion::Trick => {
            let tw = 0.042 + 0.015 * (params.elapsed_secs * 10.0).sin();
            paint_sparkle(ctx, target, 0.16, 0.18, tw, ctx.col(0xFACC15, 0.98));
            paint_sparkle(ctx, target, 0.84, 0.18, tw * 0.9, ctx.col(0x38BDF8, 0.95));
            if params.species == PetSpecies::Dino && (0.22..=0.90).contains(&params.trick_progress)
            {
                let flame_t = ((params.trick_progress - 0.22) / 0.68).clamp(0.0, 1.0);
                let env_in = (flame_t / 0.18).clamp(0.0, 1.0);
                let env_out = ((1.0 - flame_t) / 0.22).clamp(0.0, 1.0);
                let flame_env = env_in
                    * env_in
                    * (3.0 - 2.0 * env_in)
                    * env_out
                    * env_out
                    * (3.0 - 2.0 * env_out);
                let fx = 0.65 + flame_t * 0.14;
                let fy = 0.44 - (flame_t * 10.0).sin() * 0.018;
                let outer_r = (0.032 + flame_env * 0.052).max(0.008);
                ctx.circle(target, fx, fy, outer_r, ctx.col(0xF97316, 0.90 * flame_env));
                ctx.circle(
                    target,
                    fx - 0.01,
                    fy,
                    outer_r * 0.62,
                    ctx.col(0xFACC15, 0.95 * flame_env),
                );
            }
        }
        PetMotion::BellyTickle => {
            let p = (params.elapsed_secs * 2.2) % 1.0;
            paint_heart(
                ctx,
                target,
                0.20,
                0.22 - p * 0.09,
                0.048,
                ctx.col(0xF472B6, 1.0 - p * 0.4),
            );
            paint_heart(
                ctx,
                target,
                0.82,
                0.18 - p * 0.11,
                0.052,
                ctx.col(0xFB7185, 1.0 - p * 0.4),
            );
        }
        PetMotion::TailPoke if !rig.lod_mini => {
            let shock = 0.5 + 0.5 * (params.elapsed_secs * 14.0).sin();
            ctx.poly(
                target,
                &[(0.80, 0.08), (0.85, 0.08), (0.835, 0.22), (0.815, 0.22)],
                ctx.col(0xF97316, 0.96),
            );
            ctx.circle(
                target,
                0.825,
                0.265,
                0.024 + shock * 0.004,
                ctx.col(0xF97316, 0.96),
            );
        }
        PetMotion::Typing if !rig.lod_mini && !params.reduced_motion => {
            let p = (params.elapsed_secs * 6.0) % 1.0;
            paint_sparkle(
                ctx,
                target,
                0.78,
                0.60 - p * 0.08,
                0.024,
                ctx.col(0x38BDF8, 1.0 - p * 0.5),
            );
            paint_sparkle(
                ctx,
                target,
                0.86,
                0.56 - ((p + 0.5) % 1.0) * 0.08,
                0.020,
                ctx.col(0xFACC15, 0.9),
            );
        }
        PetMotion::Alert if !rig.lod_mini => {
            let bob = if params.reduced_motion {
                0.0
            } else {
                (params.elapsed_secs * 10.0).sin() * 0.015
            };
            ctx.poly(
                target,
                &[
                    (0.79, 0.08 + bob),
                    (0.84, 0.08 + bob),
                    (0.825, 0.21 + bob),
                    (0.805, 0.21 + bob),
                ],
                ctx.col(0x38BDF8, 0.96),
            );
            ctx.circle(target, 0.815, 0.255 + bob, 0.022, ctx.col(0x38BDF8, 0.96));
        }
        PetMotion::Routine(activity) if !rig.lod_mini => match activity {
            PetRoutineActivity::MorningStretch => {
                let tw = 0.032 + 0.010 * (params.elapsed_secs * 5.0).sin();
                paint_sparkle(ctx, target, 0.80, 0.20, tw, ctx.col(0xFACC15, 0.94));
                paint_sparkle(ctx, target, 0.22, 0.28, tw * 0.75, ctx.col(0xFDE047, 0.86));
            }
            PetRoutineActivity::MorningCoffee | PetRoutineActivity::AfternoonTea => {
                let cx = 0.77;
                let cy = 0.65;
                let cup_top = if activity == PetRoutineActivity::MorningCoffee {
                    0xFDE68A
                } else {
                    0xBBF7D0
                };
                let cup_bot = if activity == PetRoutineActivity::MorningCoffee {
                    0xD97706
                } else {
                    0x16A34A
                };
                ctx.ellipse_path(
                    target,
                    cx,
                    cy,
                    0.056,
                    0.062,
                    ctx.grad(180.0, cup_top, cup_bot, 0.96),
                    Some((0.014, ctx.col(0x533423, 0.88))),
                );
                ctx.stroke_cubic(
                    target,
                    (cx + 0.052, cy - 0.024),
                    &[(
                        (cx + 0.095, cy - 0.024),
                        (cx + 0.095, cy + 0.028),
                        (cx + 0.052, cy + 0.028),
                    )],
                    0.014,
                    ctx.col(0x533423, 0.84),
                );
                if !params.reduced_motion {
                    let sp = (params.elapsed_secs * 1.1) % 1.0;
                    let steam_col = ctx.col(0xF8FAFC, (1.0 - sp) * 0.78);
                    ctx.stroke_cubic(
                        target,
                        (cx - 0.014, cy - 0.075 - sp * 0.06),
                        &[(
                            (cx - 0.028, cy - 0.105 - sp * 0.06),
                            (cx + 0.004, cy - 0.125 - sp * 0.06),
                            (cx - 0.010, cy - 0.155 - sp * 0.06),
                        )],
                        0.012,
                        steam_col,
                    );
                }
            }
            PetRoutineActivity::FocusedPatrol => {
                let gx = 0.79;
                let gy = 0.60;
                ctx.stroke_line(
                    target,
                    (gx - 0.028, gy + 0.028),
                    (gx - 0.068, gy + 0.068),
                    0.018,
                    ctx.col(0x475569, 0.92),
                );
                ctx.ellipse_path(
                    target,
                    gx,
                    gy,
                    0.042,
                    0.042,
                    ctx.col(0xBAE6FD, 0.72),
                    Some((0.015, ctx.col(0x334155, 0.92))),
                );
            }
            PetRoutineActivity::LunchSnack => {
                let bx = 0.77;
                let by = 0.64;
                ctx.poly(
                    target,
                    &[
                        (bx, by - 0.060),
                        (bx - 0.062, by + 0.046),
                        (bx + 0.062, by + 0.046),
                    ],
                    ctx.col(0xFFFBEB, 0.98),
                );
                ctx.oval(
                    target,
                    bx,
                    by + 0.028,
                    0.032,
                    0.020,
                    ctx.col(0x1E293B, 0.92),
                );
                let tw = 0.028 + 0.008 * (params.elapsed_secs * 6.0).sin();
                paint_sparkle(ctx, target, 0.22, 0.24, tw, ctx.col(0xFACC15, 0.92));
            }
            PetRoutineActivity::MiddayNap | PetRoutineActivity::LateNightDoze => {
                let zp = (params.elapsed_secs * 0.7) % 1.0;
                paint_z_glyph(
                    ctx,
                    target,
                    0.75,
                    0.34 - zp * 0.10,
                    0.024,
                    ctx.col(0x93C5FD, (1.0 - zp * 0.4) * 0.88),
                );
                paint_z_glyph(
                    ctx,
                    target,
                    0.83,
                    0.22 - zp * 0.08,
                    0.032,
                    ctx.col(0xBAE6FD, (1.0 - zp * 0.5) * 0.82),
                );
            }
            PetRoutineActivity::SunsetStroll => {
                let tw = 0.030 + 0.008 * (params.elapsed_secs * 3.5).sin();
                paint_sparkle(ctx, target, 0.20, 0.22, tw, ctx.col(0xFDBA74, 0.92));
                paint_sparkle(ctx, target, 0.82, 0.26, tw * 0.8, ctx.col(0xFDE68A, 0.86));
            }
            PetRoutineActivity::NightLamp => {
                let lx = 0.80;
                let ly = 0.52;
                ctx.stroke_line(
                    target,
                    (lx, ly + 0.06),
                    (lx, ly + 0.22),
                    0.016,
                    ctx.col(0x475569, 0.92),
                );
                ctx.oval(target, lx, ly + 0.23, 0.052, 0.016, ctx.col(0x475569, 0.92));
                ctx.poly(
                    target,
                    &[
                        (lx - 0.055, ly + 0.06),
                        (lx + 0.055, ly + 0.06),
                        (lx + 0.032, ly - 0.025),
                        (lx - 0.032, ly - 0.025),
                    ],
                    ctx.col(0xFDE047, 0.94),
                );
                ctx.circle(target, lx, ly + 0.075, 0.032, ctx.col(0xFEF9C3, 0.55));
            }
            PetRoutineActivity::WeekendLounge => {
                let tw = 0.034 + 0.010 * (params.elapsed_secs * 4.5).sin();
                paint_sparkle(ctx, target, 0.82, 0.18, tw, ctx.col(0xF472B6, 0.95));
                paint_sparkle(ctx, target, 0.20, 0.26, tw * 0.85, ctx.col(0x38BDF8, 0.92));
                paint_heart(ctx, target, 0.78, 0.30, 0.038, ctx.col(0xFB7185, 0.88));
            }
        },
        _ => {}
    }

    // 2.2 Workspace alert badges (Conflict sweat drop, Bisecting magnifying glass, Rebasing blocks)
    if !rig.lod_mini && !sleeping {
        match params.alert_state {
            PetRepoAlertState::Normal => {}
            PetRepoAlertState::Conflict => {
                ctx.circle(target, 0.20, 0.22, 0.034, ctx.col(0xF59E0B, 0.92));
                ctx.poly(
                    target,
                    &[(0.185, 0.14), (0.215, 0.14), (0.20, 0.22)],
                    ctx.col(0xF59E0B, 0.92),
                );
            }
            PetRepoAlertState::Rebasing => {
                ctx.oval(target, 0.19, 0.72, 0.038, 0.026, ctx.col(0x818CF8, 0.90));
                ctx.oval(target, 0.21, 0.66, 0.036, 0.024, ctx.col(0x38BDF8, 0.90));
            }
            PetRepoAlertState::Bisecting => {
                let gx = 0.78;
                let gy = 0.62;
                ctx.stroke_line(
                    target,
                    (gx - 0.03, gy + 0.03),
                    (gx - 0.075, gy + 0.075),
                    0.020,
                    ctx.col(0x475569, 0.95),
                );
                ctx.ellipse_path(
                    target,
                    gx,
                    gy,
                    0.044,
                    0.044,
                    ctx.col(0xBAE6FD, 0.75),
                    Some((0.016, ctx.col(0x334155, 0.95))),
                );
            }
        }
    }

    // 2.25 Calm focus session halo when focusing without eyewear
    if params.motion == PetMotion::Focusing
        && !rig.lod_mini
        && !matches!(
            params.accessory,
            Some(PetAccessory::Glasses | PetAccessory::Goggles)
        )
    {
        let alpha = if params.reduced_motion {
            0.55
        } else {
            0.48 + 0.22 * (params.elapsed_secs * 2.2).sin()
        };
        ctx.ellipse_path(
            target,
            0.50,
            0.14,
            0.12,
            0.032,
            ctx.col(0x38BDF8, alpha * 0.22),
            Some((0.014, ctx.col(0x38BDF8, alpha))),
        );
    }

    // 2.3 LGTM approval stamp badge
    if params.show_lgtm_stamp && !rig.lod_mini {
        let sx = 0.80;
        let sy = 0.56;
        ctx.ellipse_path(
            target,
            sx,
            sy,
            0.070,
            0.055,
            ctx.col(0x22C55E, 0.92),
            Some((0.014, ctx.col(0x14532D, 0.95))),
        );
        ctx.stroke_line(
            target,
            (sx - 0.030, sy + 0.002),
            (sx - 0.008, sy + 0.024),
            0.016,
            ctx.col(0xFFFFFF, 0.98),
        );
        ctx.stroke_line(
            target,
            (sx - 0.008, sy + 0.024),
            (sx + 0.032, sy - 0.020),
            0.016,
            ctx.col(0xFFFFFF, 0.98),
        );
    }

    // 2.5. Species-specific edible treat being munched
    if let Some(progress) = params.treat_progress {
        paint_treat(ctx, params.species, rig, progress, target);
    }

    // 3. Tossed species-themed toy helper (also used by standalone overlay canvas)
    if let (Some(toy), Some((dx_norm, dy_norm))) = (params.toy, params.toy_rel_offset) {
        let tx = 0.50 + dx_norm;
        let arc_lift = if toy.arc_progress < 1.0 {
            -(toy.arc_progress * std::f32::consts::PI).sin() * 0.55
        } else {
            0.0
        };
        let ty = 0.76 + dy_norm + arc_lift;
        paint_standalone_toy_in_ctx(ctx, params.species, tx, ty, toy.spin, target);
    }
}

/// Paints a standalone, unclipped species-themed toy to a backend target.
pub fn paint_standalone_toy_to(
    species: PetSpecies,
    spin: f32,
    is_dark: bool,
    width: f32,
    height: f32,
    target: &mut dyn PetDrawTarget,
) {
    let ctx = DrawCtx::new_sized(width, height, false, 1.0, is_dark);
    paint_standalone_toy_in_ctx(&ctx, species, 0.50, 0.50, spin, target);
}

/// Paints a standalone, unclipped species-themed toy centered in `bounds`.
pub fn paint_standalone_toy(
    species: PetSpecies,
    spin: f32,
    is_dark: bool,
    bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
    window: &mut Window,
) {
    paint_standalone_toy_with_window(species, spin, is_dark, bounds, window);
}

fn paint_standalone_toy_in_ctx(
    ctx: &DrawCtx,
    species: PetSpecies,
    tx: f32,
    ty: f32,
    spin: f32,
    target: &mut dyn PetDrawTarget,
) {
    let ink = ctx.col(0x533423, 0.94);
    let toy_ctx = ctx.with_transform((tx, ty), (1.0, 1.0), spin * 0.35, (0.0, 0.0));
    match species {
        PetSpecies::Cat => {
            toy_ctx.ellipse_path(
                target,
                tx,
                ty,
                0.34,
                0.34,
                toy_ctx.grad(135.0, 0xFDA4AF, 0xF43F5E, 1.0),
                Some((0.09, ink)),
            );
            toy_ctx.stroke_cubic(
                target,
                (tx - 0.18, ty - 0.08),
                &[(
                    (tx - 0.04, ty - 0.18),
                    (tx + 0.08, ty + 0.04),
                    (tx + 0.20, ty - 0.06),
                )],
                0.06,
                toy_ctx.col(0xFFE4E6, 0.85),
            );
        }
        PetSpecies::Dog | PetSpecies::Shiba => {
            toy_ctx.ellipse_path(
                target,
                tx,
                ty,
                0.33,
                0.33,
                toy_ctx.grad(135.0, 0xFEF08A, 0xEAB308, 1.0),
                Some((0.09, ink)),
            );
            toy_ctx.stroke_cubic(
                target,
                (tx - 0.20, ty - 0.05),
                &[(
                    (tx - 0.06, ty + 0.10),
                    (tx + 0.06, ty + 0.10),
                    (tx + 0.20, ty - 0.05),
                )],
                0.06,
                toy_ctx.col(0xFFFFFF, 0.85),
            );
        }
        PetSpecies::Fox | PetSpecies::Dino => {
            toy_ctx.ellipse_path(
                target,
                tx,
                ty,
                0.33,
                0.33,
                toy_ctx.grad(135.0, 0x7DD3FC, 0x0284C7, 1.0),
                Some((0.09, ink)),
            );
            paint_sparkle(&toy_ctx, target, tx, ty, 0.18, toy_ctx.col(0xFEF08A, 0.96));
        }
        PetSpecies::None => {}
    }
}

fn paint_treat(
    ctx: &DrawCtx,
    species: PetSpecies,
    rig: &EvaluatedRig,
    progress: f32,
    target: &mut dyn PetDrawTarget,
) {
    let p = progress.clamp(0.0, 1.0);
    if p >= 0.995 || species == PetSpecies::None {
        return;
    }
    let tx = rig.anchor_paw_hold.0.clamp(0.58, 0.78);
    let chew_phase = (p - 0.20).max(0.0) * TAU * 4.5;
    let chew = chew_phase.sin();
    let (drop_y, scale, angle) = if p < 0.22 {
        let drop_t = (p / 0.22).clamp(0.0, 1.0);
        let smooth = drop_t * drop_t * (3.0 - 2.0 * drop_t);
        let y = 0.18 + (0.56 - 0.18) * smooth;
        let s = 0.68 + 0.32 * smooth;
        let a = -0.36 + 0.18 * smooth;
        (y, s, a)
    } else {
        let eat_t = ((p - 0.22) / 0.78).clamp(0.0, 1.0);
        let fade_out = 1.0 - ((eat_t - 0.82) / 0.18).clamp(0.0, 1.0);
        let fade_smooth = fade_out * fade_out * (3.0 - 2.0 * fade_out);
        let nibble_bob = chew * 0.012 * fade_smooth;
        let base_scale = (1.0 - eat_t * 0.70).max(0.28);
        let nibble_pulse = 1.0 + chew * 0.04;
        let s = (base_scale * nibble_pulse * fade_smooth).max(0.02);
        let a = -0.18 + chew * 0.10 * fade_smooth;
        (0.56 + nibble_bob, s, a)
    };
    let treat_ctx = ctx.with_transform((tx, drop_y), (scale, scale), angle, (0.0, 0.0));
    let ink = treat_ctx.col(0x533423, 0.90);

    match species {
        PetSpecies::Cat => {
            // Golden dried fish with tail fin
            treat_ctx.poly(
                target,
                &[
                    (tx + 0.05, drop_y),
                    (tx + 0.11, drop_y - 0.045),
                    (tx + 0.11, drop_y + 0.045),
                ],
                treat_ctx.col(0xF59E0B, 1.0),
            );
            treat_ctx.ellipse_path(
                target,
                tx - 0.01,
                drop_y,
                0.075,
                0.042,
                treat_ctx.grad(90.0, 0xFDE68A, 0xF59E0B, 1.0),
                Some((0.014, ink)),
            );
            treat_ctx.circle(target, tx - 0.045, drop_y - 0.008, 0.009, ink);
        }
        PetSpecies::Dog | PetSpecies::Shiba => {
            // Cream bone biscuit
            let bone_fill = treat_ctx.grad(90.0, 0xFEF3C7, 0xFDE68A, 1.0);
            treat_ctx.circle(target, tx - 0.055, drop_y - 0.022, 0.022, ink);
            treat_ctx.circle(target, tx - 0.055, drop_y + 0.022, 0.022, ink);
            treat_ctx.circle(target, tx + 0.055, drop_y - 0.022, 0.022, ink);
            treat_ctx.circle(target, tx + 0.055, drop_y + 0.022, 0.022, ink);
            treat_ctx.ellipse_path(
                target,
                tx,
                drop_y,
                0.06,
                0.025,
                bone_fill,
                Some((0.012, ink)),
            );
            treat_ctx.circle(
                target,
                tx - 0.052,
                drop_y - 0.020,
                0.016,
                treat_ctx.col(0xFEF3C7, 1.0),
            );
            treat_ctx.circle(
                target,
                tx - 0.052,
                drop_y + 0.020,
                0.016,
                treat_ctx.col(0xFEF3C7, 1.0),
            );
            treat_ctx.circle(
                target,
                tx + 0.052,
                drop_y - 0.020,
                0.016,
                treat_ctx.col(0xFEF3C7, 1.0),
            );
            treat_ctx.circle(
                target,
                tx + 0.052,
                drop_y + 0.020,
                0.016,
                treat_ctx.col(0xFEF3C7, 1.0),
            );
        }
        PetSpecies::Fox => {
            // Sweet red forest berry + tiny green leaf
            treat_ctx.ellipse_path(
                target,
                tx,
                drop_y,
                0.055,
                0.052,
                treat_ctx.grad(135.0, 0xFB7185, 0xE11D48, 1.0),
                Some((0.014, ink)),
            );
            treat_ctx.ellipse_path(
                target,
                tx + 0.02,
                drop_y - 0.052,
                0.032,
                0.016,
                treat_ctx.grad(0.0, 0x4ADE80, 0x16A34A, 1.0),
                None,
            );
            treat_ctx.circle(
                target,
                tx - 0.018,
                drop_y - 0.018,
                0.012,
                treat_ctx.col(0xFFF1F2, 0.85),
            );
        }
        PetSpecies::Dino => {
            // Crisp green leaf snack
            treat_ctx.ellipse_path(
                target,
                tx,
                drop_y,
                0.068,
                0.042,
                treat_ctx.grad(90.0, 0x86EFAC, 0x22C55E, 1.0),
                Some((0.014, ink)),
            );
            treat_ctx.stroke_cubic(
                target,
                (tx - 0.045, drop_y),
                &[(
                    (tx - 0.01, drop_y - 0.008),
                    (tx + 0.02, drop_y),
                    (tx + 0.05, drop_y + 0.004),
                )],
                0.012,
                treat_ctx.col(0x14532D, 0.72),
            );
        }
        PetSpecies::None => {}
    }

    // Munch crumbs flying gently around mouth while chewing
    if (0.24..0.92).contains(&p) {
        let crumb_fade = ((0.92 - p) / 0.14).clamp(0.0, 1.0);
        let crumb_phase = ((p - 0.24) * 4.5) % 1.0;
        let alpha = (1.0 - crumb_phase) * 0.85 * crumb_fade;
        ctx.circle(
            target,
            tx + 0.05 + crumb_phase * 0.05,
            drop_y - 0.03 - crumb_phase * 0.05,
            0.012,
            ctx.col(0xFDE68A, alpha),
        );
        ctx.circle(
            target,
            tx + 0.03 + crumb_phase * 0.07,
            drop_y + 0.02 + crumb_phase * 0.04,
            0.010,
            ctx.col(0xFDBA74, alpha),
        );
    }
}
