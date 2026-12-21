use crate::model::PetSpecies;
use crate::painter::{DrawCtx, PetDrawTarget, paint_standalone_toy_with_window};
use crate::rig::EvaluatedRig;
use gpui_kit::Window;
use std::f32::consts::TAU;

use super::*;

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

pub(super) fn paint_standalone_toy_in_ctx(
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

pub(super) fn paint_treat(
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
