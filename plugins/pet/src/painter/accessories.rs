use crate::model::PetAccessory;
use crate::painter::{DrawCtx, PetDrawTarget, PetRenderParams, body_bone_ctx, head_bone_ctx};
use crate::rig::EvaluatedRig;

const INK_HEX: u32 = 0x533423;

pub fn paint_back_accessory(
    ctx: &DrawCtx,
    accessory: PetAccessory,
    _params: &PetRenderParams,
    rig: &EvaluatedRig,
    target: &mut dyn PetDrawTarget,
) {
    if accessory != PetAccessory::Cape || rig.lod_mini || rig.curled_sleep {
        return;
    }

    let billow = rig.cape_billow;
    let body_ctx = body_bone_ctx(ctx, rig);
    let ink = body_ctx.col(INK_HEX, 0.92);
    let cape_grad = body_ctx.grad(150.0, 0xF43F5E, 0xBE123C, 0.96);

    // Heroic mini red cape billowing softly behind shoulders
    let tail_x = 0.22 - billow * 0.08;
    let tail_y = 0.74 - billow * 0.05;
    body_ctx.fill_and_stroke_cubic(
        target,
        (0.42, 0.56),
        &[
            ((0.30, 0.58), (tail_x + 0.02, 0.65), (tail_x, tail_y)),
            ((tail_x + 0.09, tail_y + 0.05), (0.38, 0.78), (0.48, 0.74)),
            ((0.46, 0.66), (0.44, 0.60), (0.42, 0.56)),
        ],
        cape_grad,
        Some((0.022, ink)),
    );
}

pub fn paint_front_accessory(
    ctx: &DrawCtx,
    accessory: PetAccessory,
    params: &PetRenderParams,
    rig: &EvaluatedRig,
    target: &mut dyn PetDrawTarget,
) {
    let body_ctx = body_bone_ctx(ctx, rig);
    let head_ctx = head_bone_ctx(&body_ctx, rig);
    let ink = ctx.col(INK_HEX, 0.94);
    let stroke_w = if rig.lod_mini { 0.032 } else { 0.022 };

    match accessory {
        PetAccessory::Crown => {
            let (cx, cy) = rig.anchor_head_top;
            let s = if rig.lod_mini { 1.15 } else { 1.0 };
            let gold = head_ctx.grad(180.0, 0xFDE047, 0xEAB308, 1.0);
            head_ctx.fill_and_stroke_cubic(
                target,
                (cx - 0.10 * s, cy + 0.02 * s),
                &[
                    (
                        (cx - 0.11 * s, cy - 0.02 * s),
                        (cx - 0.12 * s, cy - 0.06 * s),
                        (cx - 0.11 * s, cy - 0.09 * s),
                    ),
                    (
                        (cx - 0.07 * s, cy - 0.04 * s),
                        (cx - 0.05 * s, cy - 0.04 * s),
                        (cx, cy - 0.12 * s),
                    ),
                    (
                        (cx + 0.05 * s, cy - 0.04 * s),
                        (cx + 0.07 * s, cy - 0.04 * s),
                        (cx + 0.11 * s, cy - 0.09 * s),
                    ),
                    (
                        (cx + 0.12 * s, cy - 0.06 * s),
                        (cx + 0.11 * s, cy - 0.02 * s),
                        (cx + 0.10 * s, cy + 0.02 * s),
                    ),
                    (
                        (cx + 0.04 * s, cy + 0.03 * s),
                        (cx - 0.04 * s, cy + 0.03 * s),
                        (cx - 0.10 * s, cy + 0.02 * s),
                    ),
                ],
                gold,
                Some((stroke_w, ink)),
            );
            head_ctx.circle(
                target,
                cx,
                cy - 0.02 * s,
                0.018 * s,
                head_ctx.col(0xFB7185, 0.98),
            );
        }
        PetAccessory::StarHat => {
            let (cx, cy) = rig.anchor_head_top;
            let tip_lag = -rig.head_tilt * 0.08 + params.physics.scarf_wave_phase.sin() * 0.015;
            let hat_grad = head_ctx.grad(180.0, 0x818CF8, 0x4F46E5, 1.0);
            head_ctx.fill_and_stroke_cubic(
                target,
                (cx - 0.13, cy + 0.02),
                &[
                    (
                        (cx - 0.08, cy - 0.06),
                        (cx - 0.04 + tip_lag, cy - 0.14),
                        (cx + tip_lag, cy - 0.17),
                    ),
                    (
                        (cx + 0.05 + tip_lag, cy - 0.13),
                        (cx + 0.09, cy - 0.06),
                        (cx + 0.13, cy + 0.02),
                    ),
                    (
                        (cx + 0.04, cy + 0.04),
                        (cx - 0.04, cy + 0.04),
                        (cx - 0.13, cy + 0.02),
                    ),
                ],
                hat_grad,
                Some((stroke_w, ink)),
            );
            head_ctx.ellipse_path(
                target,
                cx,
                cy + 0.025,
                0.155,
                0.030,
                head_ctx.col(0x4338CA, 1.0),
                Some((stroke_w * 0.9, ink)),
            );
            // Tiny golden star pom-pom
            let sx = cx + tip_lag;
            let sy = cy - 0.17;
            let r = 0.034;
            head_ctx.poly(
                target,
                &[
                    (sx, sy - r),
                    (sx + r * 0.34, sy - r * 0.34),
                    (sx + r, sy),
                    (sx + r * 0.34, sy + r * 0.34),
                    (sx, sy + r),
                    (sx - r * 0.34, sy + r * 0.34),
                    (sx - r, sy),
                    (sx - r * 0.34, sy - r * 0.34),
                ],
                head_ctx.col(0xFACC15, 1.0),
            );
        }
        PetAccessory::Halo => {
            let (cx, cy) = rig.anchor_head_top;
            let float_y = (params.elapsed_secs * 2.8).sin() * 0.015;
            let hy = cy - 0.07 + float_y;
            head_ctx.oval(target, cx, hy, 0.15, 0.046, head_ctx.col(0xFEF08A, 0.38));
            head_ctx.ellipse_path(
                target,
                cx,
                hy,
                0.125,
                0.030,
                head_ctx.col(0xFEF08A, 0.0),
                Some((stroke_w * 1.15, head_ctx.col(0xFACC15, 0.98))),
            );
        }
        PetAccessory::Goggles => {
            // Sits perched on forehead at rest; slides down over eyes when Busy!
            let base_y = if rig.goggles_on_eyes { 0.395 } else { 0.245 };
            let cx = 0.50;
            let frame_col = head_ctx.col(0x0EA5E9, 1.0);
            let lens_bg = head_ctx.grad(135.0, 0xBAE6FD, 0x38BDF8, 0.85);
            // Strap
            head_ctx.stroke_line(
                target,
                (cx - 0.21, base_y),
                (cx + 0.21, base_y),
                0.022,
                head_ctx.col(0x334155, 0.90),
            );
            // Twin rounded aviator lenses
            for lx in [cx - 0.095, cx + 0.095] {
                head_ctx.ellipse_path(
                    target,
                    lx,
                    base_y,
                    0.068,
                    0.050,
                    lens_bg,
                    Some((stroke_w, frame_col)),
                );
                head_ctx.stroke_line(
                    target,
                    (lx - 0.032, base_y - 0.018),
                    (lx - 0.010, base_y + 0.010),
                    0.010,
                    head_ctx.col(0xFFFFFF, 0.72),
                );
            }
        }
        PetAccessory::Scarf => {
            if rig.lod_mini {
                return;
            }
            let (_, ny) = rig.anchor_neck;
            let flutter = rig.scarf_flutter;
            let scarf_grad = body_ctx.grad(180.0, 0xFB7185, 0xE11D48, 1.0);
            // Cozy knit neck wrap
            body_ctx.stroke_cubic(
                target,
                (0.35, ny),
                &[((0.44, ny + 0.05), (0.56, ny + 0.05), (0.65, ny))],
                0.064,
                ink,
            );
            body_ctx.stroke_cubic(
                target,
                (0.35, ny),
                &[((0.44, ny + 0.05), (0.56, ny + 0.05), (0.65, ny))],
                0.044,
                body_ctx.col(0xF43F5E, 1.0),
            );
            // Dual trailing knitted scarf tails fluttering with physics
            body_ctx.fill_and_stroke_cubic(
                target,
                (0.37, ny + 0.02),
                &[
                    (
                        (0.30 - flutter * 0.04, ny + 0.07),
                        (0.26 - flutter * 0.08, ny + 0.12),
                        (0.24 - flutter * 0.10, ny + 0.16),
                    ),
                    (
                        (0.28 - flutter * 0.07, ny + 0.17),
                        (0.33, ny + 0.13),
                        (0.39, ny + 0.06),
                    ),
                    ((0.39, ny + 0.04), (0.38, ny + 0.02), (0.37, ny + 0.02)),
                ],
                scarf_grad,
                Some((stroke_w * 0.85, ink)),
            );
        }
        PetAccessory::CoffeeCup => {
            if rig.lod_mini || rig.curled_sleep {
                return;
            }
            let (hx, hy) = rig.anchor_paw_hold;
            // Warm ceramic mug held beside paw
            body_ctx.ellipse_path(
                target,
                hx,
                hy,
                0.052,
                0.058,
                body_ctx.grad(180.0, 0xFFFBEB, 0xFDE68A, 1.0),
                Some((stroke_w * 0.85, ink)),
            );
            // Handle
            body_ctx.stroke_cubic(
                target,
                (hx + 0.045, hy - 0.018),
                &[(
                    (hx + 0.085, hy - 0.018),
                    (hx + 0.085, hy + 0.026),
                    (hx + 0.045, hy + 0.026),
                )],
                0.014,
                ink,
            );
            // Coffee rim & sleeve
            body_ctx.oval(
                target,
                hx,
                hy - 0.042,
                0.044,
                0.014,
                body_ctx.col(0x92400E, 0.95),
            );
            // Rising curved steam wisps
            let steam_phase = (params.elapsed_secs * 2.2) % 1.0;
            let sy = hy - 0.08 - steam_phase * 0.06;
            let sx_wiggle = (params.elapsed_secs * 4.0).sin() * 0.012;
            body_ctx.stroke_cubic(
                target,
                (hx - 0.012, sy + 0.03),
                &[(
                    (hx + sx_wiggle, sy + 0.015),
                    (hx - sx_wiggle, sy),
                    (hx + 0.008, sy - 0.02),
                )],
                0.012,
                body_ctx.col(0xCBD5E1, (1.0 - steam_phase) * 0.85),
            );
        }
        PetAccessory::Glasses => {
            let cy = if rig.curled_sleep { 0.42 } else { 0.405 };
            let cx = 0.50;
            let frame_col = head_ctx.col(0x334155, 0.95);
            let lens_bg = head_ctx.grad(135.0, 0xE0F2FE, 0xBAE6FD, 0.38);
            let lens_r = if rig.lod_mini { 0.062 } else { 0.056 };
            // Thin bridge and side temples
            head_ctx.stroke_line(
                target,
                (cx - 0.036, cy),
                (cx + 0.036, cy),
                stroke_w * 0.75,
                frame_col,
            );
            if !rig.lod_mini {
                head_ctx.stroke_line(
                    target,
                    (cx - 0.148, cy - 0.008),
                    (cx - 0.195, cy - 0.018),
                    stroke_w * 0.65,
                    frame_col,
                );
                head_ctx.stroke_line(
                    target,
                    (cx + 0.148, cy - 0.008),
                    (cx + 0.195, cy - 0.018),
                    stroke_w * 0.65,
                    frame_col,
                );
            }
            for lx in [cx - 0.092, cx + 0.092] {
                head_ctx.ellipse_path(
                    target,
                    lx,
                    cy,
                    lens_r,
                    lens_r * 0.92,
                    lens_bg,
                    Some((stroke_w * 0.85, frame_col)),
                );
                if !rig.lod_mini {
                    head_ctx.stroke_line(
                        target,
                        (lx - 0.025, cy - 0.018),
                        (lx - 0.008, cy + 0.006),
                        0.009,
                        head_ctx.col(0xFFFFFF, 0.68),
                    );
                }
            }
        }
        PetAccessory::Bowtie => {
            if rig.curled_sleep {
                return;
            }
            let (_, ny) = rig.anchor_neck;
            let cx = 0.50;
            let by = ny + 0.024;
            let bow_grad = body_ctx.grad(180.0, 0xFB7185, 0xE11D48, 1.0);
            let s = if rig.lod_mini { 1.15 } else { 1.0 };
            body_ctx.poly(
                target,
                &[
                    (cx, by),
                    (cx - 0.075 * s, by - 0.042 * s),
                    (cx - 0.075 * s, by + 0.042 * s),
                ],
                body_ctx.col(0xE11D48, 0.98),
            );
            body_ctx.poly(
                target,
                &[
                    (cx, by),
                    (cx + 0.075 * s, by - 0.042 * s),
                    (cx + 0.075 * s, by + 0.042 * s),
                ],
                body_ctx.col(0xE11D48, 0.98),
            );
            body_ctx.ellipse_path(
                target,
                cx,
                by,
                0.024 * s,
                0.022 * s,
                bow_grad,
                Some((stroke_w * 0.8, ink)),
            );
        }
        PetAccessory::HardHat => {
            let (cx, cy) = rig.anchor_head_top;
            let s = if rig.lod_mini { 1.12 } else { 1.0 };
            let hat_grad = head_ctx.grad(180.0, 0xFDE047, 0xF59E0B, 1.0);
            // Yellow safety dome
            head_ctx.fill_and_stroke_cubic(
                target,
                (cx - 0.140 * s, cy + 0.020 * s),
                &[
                    (
                        (cx - 0.135 * s, cy - 0.085 * s),
                        (cx - 0.065 * s, cy - 0.135 * s),
                        (cx, cy - 0.135 * s),
                    ),
                    (
                        (cx + 0.065 * s, cy - 0.135 * s),
                        (cx + 0.135 * s, cy - 0.085 * s),
                        (cx + 0.140 * s, cy + 0.020 * s),
                    ),
                    (
                        (cx + 0.060 * s, cy + 0.032 * s),
                        (cx - 0.060 * s, cy + 0.032 * s),
                        (cx - 0.140 * s, cy + 0.020 * s),
                    ),
                ],
                hat_grad,
                Some((stroke_w * 0.95, ink)),
            );
            // Top protective rib + visor brim
            head_ctx.stroke_line(
                target,
                (cx, cy - 0.130 * s),
                (cx, cy - 0.012 * s),
                0.022 * s,
                head_ctx.col(0xFEF08A, 0.92),
            );
            head_ctx.ellipse_path(
                target,
                cx + 0.012 * s,
                cy + 0.022 * s,
                0.165 * s,
                0.030 * s,
                head_ctx.col(0xD97706, 0.98),
                Some((stroke_w * 0.85, ink)),
            );
        }
        PetAccessory::Cape => {}
    }
}
