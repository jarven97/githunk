mod head_face;
use head_face::*;

use gpui_kit::Hsla;

use crate::model::PetSpecies;
use crate::painter::{DrawCtx, PetDrawTarget, PetRenderParams, body_bone_ctx, head_bone_ctx};
use crate::rig::EvaluatedRig;

#[derive(Clone, Copy)]
struct SpeciesPalette {
    fur_top: u32,
    fur_bot: u32,
    belly: u32,
    accent: u32,
    inner_ear: u32,
    ink: u32,
    nose: u32,
    blush: u32,
    paw_pad: u32,
}

fn palette(species: PetSpecies) -> SpeciesPalette {
    match species {
        PetSpecies::Cat => SpeciesPalette {
            fur_top: 0xFFC582,
            fur_bot: 0xF59E56,
            belly: 0xFFF7E9,
            accent: 0xC96C2E,
            inner_ear: 0xFFB0C4,
            ink: 0x5B3726,
            nose: 0xFF7B9E,
            blush: 0xFF8AA8,
            paw_pad: 0xFFF7E9,
        },
        PetSpecies::Dog => SpeciesPalette {
            fur_top: 0xFFE9BF,
            fur_bot: 0xF5CB8C,
            belly: 0xFFFBF2,
            accent: 0xC67D46,
            inner_ear: 0xB36836,
            ink: 0x533423,
            nose: 0x4A2E20,
            blush: 0xFF8CA6,
            paw_pad: 0xFFFBF2,
        },
        PetSpecies::Fox => SpeciesPalette {
            fur_top: 0xFF8C4B,
            fur_bot: 0xEA5E24,
            belly: 0xFFFDF7,
            accent: 0x3D251C,
            inner_ear: 0xFFF6E6,
            ink: 0x4B2618,
            nose: 0x2F1B15,
            blush: 0xFF7E9D,
            paw_pad: 0x3D251C,
        },
        PetSpecies::Shiba => SpeciesPalette {
            fur_top: 0xF7BD5A,
            fur_bot: 0xE29732,
            belly: 0xFFFDF6,
            accent: 0xE14848,
            inner_ear: 0xFDE0BF,
            ink: 0x52311E,
            nose: 0x38231A,
            blush: 0xFF88A3,
            paw_pad: 0xFFFDF6,
        },
        PetSpecies::Dino => SpeciesPalette {
            fur_top: 0x7CE3A6,
            fur_bot: 0x48BC7A,
            belly: 0xFEF0A6,
            accent: 0xFBBF24,
            inner_ear: 0x2B955A,
            ink: 0x23523B,
            nose: 0x23523B,
            blush: 0xFF8FA8,
            paw_pad: 0x7CE3A6,
        },
        PetSpecies::None => SpeciesPalette {
            fur_top: 0xFFFFFF,
            fur_bot: 0xFFFFFF,
            belly: 0xFFFFFF,
            accent: 0xFFFFFF,
            inner_ear: 0xFFFFFF,
            ink: 0x000000,
            nose: 0x000000,
            blush: 0xFFFFFF,
            paw_pad: 0xFFFFFF,
        },
    }
}

pub fn paint_species_puppet(
    ctx: &DrawCtx,
    params: &PetRenderParams,
    rig: &EvaluatedRig,
    target: &mut dyn PetDrawTarget,
) {
    let pal = palette(params.species);
    let body_ctx = body_bone_ctx(ctx, rig);
    let head_ctx = head_bone_ctx(&body_ctx, rig);

    let stroke_w = if rig.lod_mini { 0.042 } else { 0.028 };
    let ink = ctx.col(pal.ink, 0.96);

    // Subtle dark-mode warm rim halo so dark-furred accents never sink into dark themes
    if ctx.is_dark && !rig.lod_mini {
        let rim = ctx.col(0xFFFBEB, 0.08);
        let rim_cy = if rig.curled_sleep { 0.62 } else { 0.52 };
        body_ctx.oval(target, 0.50, rim_cy, 0.34, 0.31, rim);
    }

    if rig.curled_sleep {
        paint_curled_sleep(
            params.species,
            &body_ctx,
            &head_ctx,
            rig,
            &pal,
            stroke_w,
            ink,
            target,
        );
        return;
    }

    if rig.lod_mini {
        paint_mini_badge(
            params.species,
            &body_ctx,
            &head_ctx,
            rig,
            &pal,
            stroke_w,
            ink,
            target,
        );
        return;
    }

    // 1. Tail (behind torso)
    paint_tail(params.species, &body_ctx, rig, &pal, stroke_w, ink, target);

    // 2. Torso & Stubby Paws/Feet
    paint_torso_and_limbs(params.species, &body_ctx, rig, &pal, stroke_w, ink, target);

    // 3. Head, Ears, Species Markings
    paint_head_and_ears(params.species, &head_ctx, rig, &pal, stroke_w, ink, target);

    // 4. Expressive Eyes, Blush, Whiskers, Nose & Mouth
    paint_face_details(params.species, &head_ctx, rig, &pal, stroke_w, ink, target);
}

#[allow(clippy::too_many_arguments)]
fn paint_mini_badge(
    species: PetSpecies,
    body_ctx: &DrawCtx,
    head_ctx: &DrawCtx,
    rig: &EvaluatedRig,
    pal: &SpeciesPalette,
    stroke_w: f32,
    ink: Hsla,
    target: &mut dyn PetDrawTarget,
) {
    // Mini StatusBar LOD: big expressive head + small peeking tail & ears
    paint_tail(species, body_ctx, rig, pal, stroke_w * 0.9, ink, target);
    // Tiny grounded paws peeking below chin
    let paw_bg = body_ctx.col(pal.paw_pad, 1.0);
    body_ctx.ellipse_path(
        target,
        0.37,
        0.80,
        0.09,
        0.075,
        paw_bg,
        Some((stroke_w * 0.85, ink)),
    );
    body_ctx.ellipse_path(
        target,
        0.63,
        0.80,
        0.09,
        0.075,
        paw_bg,
        Some((stroke_w * 0.85, ink)),
    );

    let mini_head = head_ctx;
    paint_head_and_ears(species, mini_head, rig, pal, stroke_w, ink, target);
    paint_face_details(species, mini_head, rig, pal, stroke_w, ink, target);
}

#[allow(clippy::too_many_arguments)]
fn paint_curled_sleep(
    species: PetSpecies,
    body_ctx: &DrawCtx,
    head_ctx: &DrawCtx,
    rig: &EvaluatedRig,
    pal: &SpeciesPalette,
    stroke_w: f32,
    ink: Hsla,
    target: &mut dyn PetDrawTarget,
) {
    let fur_grad = body_ctx.grad(180.0, pal.fur_top, pal.fur_bot, 1.0);
    let belly_col = body_ctx.col(pal.belly, 1.0);

    // Cozy curled loaf / cinnamon-roll ball
    body_ctx.ellipse_path(
        target,
        0.51,
        0.68,
        0.28,
        0.18,
        fur_grad,
        Some((stroke_w, ink)),
    );

    // Species markings on curled back
    match species {
        PetSpecies::Cat => {
            let stripe = body_ctx.col(pal.accent, 0.72);
            body_ctx.stroke_cubic(
                target,
                (0.46, 0.53),
                &[((0.50, 0.56), (0.52, 0.60), (0.50, 0.63))],
                0.024,
                stripe,
            );
            body_ctx.stroke_cubic(
                target,
                (0.56, 0.54),
                &[((0.60, 0.57), (0.61, 0.61), (0.58, 0.64))],
                0.022,
                stripe,
            );
        }
        PetSpecies::Dino => {
            for (sx, sy, r) in [
                (0.56, 0.52, 0.042),
                (0.66, 0.56, 0.038),
                (0.73, 0.64, 0.034),
            ] {
                body_ctx.ellipse_path(
                    target,
                    sx,
                    sy,
                    r,
                    r,
                    body_ctx.col(pal.accent, 1.0),
                    Some((stroke_w * 0.75, ink)),
                );
            }
        }
        _ => {}
    }

    // Resting head tucked on front paws
    let sleep_head = head_ctx;
    paint_head_and_ears(species, sleep_head, rig, pal, stroke_w, ink, target);
    paint_face_details(species, sleep_head, rig, pal, stroke_w, ink, target);

    // Front tucked paws under chin (Dog rests chin on paws)
    body_ctx.ellipse_path(
        target,
        0.34,
        0.76,
        0.072,
        0.048,
        belly_col,
        Some((stroke_w * 0.85, ink)),
    );
    body_ctx.ellipse_path(
        target,
        0.49,
        0.77,
        0.072,
        0.048,
        belly_col,
        Some((stroke_w * 0.85, ink)),
    );

    // Cozy tail wrapped around side (Fox uses huge fluffy tail as a blanket!)
    match species {
        PetSpecies::Fox => {
            body_ctx.fill_and_stroke_cubic(
                target,
                (0.56, 0.78),
                &[
                    ((0.82, 0.76), (0.86, 0.55), (0.68, 0.54)),
                    ((0.56, 0.54), (0.50, 0.68), (0.56, 0.78)),
                ],
                body_ctx.grad(140.0, pal.fur_top, pal.belly, 1.0),
                Some((stroke_w, ink)),
            );
        }
        PetSpecies::Shiba => {
            body_ctx.ellipse_path(
                target,
                0.73,
                0.67,
                0.088,
                0.088,
                fur_grad,
                Some((stroke_w * 0.9, ink)),
            );
            body_ctx.ellipse_path(
                target,
                0.73,
                0.67,
                0.032,
                0.032,
                body_ctx.col(pal.belly, 0.9),
                Some((stroke_w * 0.7, ink)),
            );
        }
        _ => {
            let tail_tip = if species == PetSpecies::Cat {
                pal.belly
            } else {
                pal.fur_top
            };
            body_ctx.stroke_cubic(
                target,
                (0.72, 0.70),
                &[((0.84, 0.74), (0.76, 0.85), (0.56, 0.82))],
                0.068,
                ink,
            );
            body_ctx.stroke_cubic(
                target,
                (0.72, 0.70),
                &[((0.84, 0.74), (0.76, 0.85), (0.56, 0.82))],
                0.044,
                body_ctx.col(tail_tip, 1.0),
            );
        }
    }
}

fn paint_tail(
    species: PetSpecies,
    ctx: &DrawCtx,
    rig: &EvaluatedRig,
    pal: &SpeciesPalette,
    stroke_w: f32,
    ink: Hsla,
    target: &mut dyn PetDrawTarget,
) {
    let tail_ctx = ctx.with_transform((0.36, 0.71), (1.0, 1.0), rig.tail_angle, (0.0, 0.0));
    match species {
        PetSpecies::Cat => {
            // Graceful S-curved slender cat tail with cream tip
            let c1 = (0.19, 0.76 + rig.tail_curl * 0.25);
            let c2 = (0.14, 0.48);
            let end = (0.24, 0.44 + rig.tail_curl * 0.18);
            tail_ctx.stroke_cubic(target, (0.35, 0.71), &[(c1, c2, end)], 0.078, ink);
            tail_ctx.stroke_cubic(
                target,
                (0.35, 0.71),
                &[(c1, c2, end)],
                0.052,
                tail_ctx.col(pal.fur_top, 1.0),
            );
            tail_ctx.circle(target, end.0, end.1, 0.032, tail_ctx.col(pal.belly, 1.0));
        }
        PetSpecies::Dog => {
            // Plump cheerful wagging puppy tail
            let tip = (0.18, 0.56 + rig.tail_curl * 0.14);
            tail_ctx.stroke_cubic(
                target,
                (0.35, 0.70),
                &[((0.24, 0.68), (0.19, 0.62), tip)],
                0.088,
                ink,
            );
            tail_ctx.stroke_cubic(
                target,
                (0.35, 0.70),
                &[((0.24, 0.68), (0.19, 0.62), tip)],
                0.060,
                tail_ctx.col(pal.accent, 1.0),
            );
        }
        PetSpecies::Fox => {
            // Big lush fluffy fox tail with cream tip
            tail_ctx.fill_and_stroke_cubic(
                target,
                (0.36, 0.71),
                &[
                    ((0.18, 0.74), (0.08, 0.52), (0.18, 0.42)),
                    ((0.28, 0.36), (0.36, 0.54), (0.36, 0.71)),
                ],
                tail_ctx.grad(135.0, pal.belly, pal.fur_bot, 1.0),
                Some((stroke_w, ink)),
            );
        }
        PetSpecies::Shiba => {
            // Iconic curled donut Shiba tail perched on rump
            let donut_ctx =
                ctx.with_transform((0.29, 0.62), (1.0, 1.0), rig.tail_angle * 0.5, (0.0, 0.0));
            donut_ctx.ellipse_path(
                target,
                0.27,
                0.61,
                0.095,
                0.095,
                donut_ctx.grad(180.0, pal.fur_top, pal.fur_bot, 1.0),
                Some((stroke_w, ink)),
            );
            donut_ctx.ellipse_path(
                target,
                0.27,
                0.61,
                0.036,
                0.036,
                donut_ctx.col(pal.belly, 0.95),
                Some((stroke_w * 0.75, ink)),
            );
        }
        PetSpecies::Dino => {
            // Plump tapered dino tail with dorsal spike
            tail_ctx.fill_and_stroke_cubic(
                target,
                (0.37, 0.66),
                &[
                    ((0.24, 0.66), (0.12, 0.60), (0.10, 0.56)),
                    ((0.12, 0.72), (0.24, 0.78), (0.37, 0.77)),
                ],
                tail_ctx.grad(180.0, pal.fur_top, pal.fur_bot, 1.0),
                Some((stroke_w, ink)),
            );
            tail_ctx.ellipse_path(
                target,
                0.21,
                0.60,
                0.036,
                0.036,
                tail_ctx.col(pal.accent, 1.0),
                Some((stroke_w * 0.75, ink)),
            );
        }
        PetSpecies::None => {}
    }
}

fn paint_torso_and_limbs(
    species: PetSpecies,
    ctx: &DrawCtx,
    rig: &EvaluatedRig,
    pal: &SpeciesPalette,
    stroke_w: f32,
    ink: Hsla,
    target: &mut dyn PetDrawTarget,
) {
    let foot_col = ctx.col(pal.paw_pad, 1.0);
    let fur_grad = ctx.grad(180.0, pal.fur_top, pal.fur_bot, 1.0);

    // Back / Left foot
    let fl = (0.41 + rig.foot_l_offset.0, 0.80 + rig.foot_l_offset.1);
    let fr = (0.59 + rig.foot_r_offset.0, 0.80 + rig.foot_r_offset.1);
    ctx.ellipse_path(
        target,
        fl.0,
        fl.1,
        0.068,
        0.056,
        foot_col,
        Some((stroke_w, ink)),
    );

    // Plump soft pear-shaped body
    let body_cx = if species == PetSpecies::Dino {
        0.49
    } else {
        0.50
    };
    ctx.fill_and_stroke_cubic(
        target,
        (body_cx - 0.16, 0.56),
        &[
            (
                (body_cx - 0.21, 0.68),
                (body_cx - 0.17, 0.81),
                (body_cx, 0.81),
            ),
            (
                (body_cx + 0.17, 0.81),
                (body_cx + 0.21, 0.68),
                (body_cx + 0.16, 0.56),
            ),
            (
                (body_cx + 0.10, 0.49),
                (body_cx - 0.10, 0.49),
                (body_cx - 0.16, 0.56),
            ),
        ],
        fur_grad,
        Some((stroke_w, ink)),
    );

    // Cream belly oval
    ctx.ellipse_path(
        target,
        body_cx + 0.02,
        0.69,
        0.108,
        0.095,
        ctx.col(pal.belly, 0.96),
        None,
    );

    // Dino cute horizontal butter belly stripes + lower back spikes
    if species == PetSpecies::Dino {
        let stripe_col = ctx.col(0xF59E0B, 0.40);
        ctx.stroke_line(target, (0.44, 0.64), (0.57, 0.64), 0.015, stripe_col);
        ctx.stroke_line(target, (0.43, 0.70), (0.58, 0.70), 0.015, stripe_col);
        ctx.stroke_line(target, (0.45, 0.75), (0.56, 0.75), 0.014, stripe_col);
        for (sx, sy) in [(0.33, 0.55), (0.31, 0.64)] {
            ctx.ellipse_path(
                target,
                sx,
                sy,
                0.036,
                0.036,
                ctx.col(pal.accent, 1.0),
                Some((stroke_w * 0.75, ink)),
            );
        }
    }

    // Front / Right foot
    ctx.ellipse_path(
        target,
        fr.0,
        fr.1,
        0.068,
        0.056,
        foot_col,
        Some((stroke_w, ink)),
    );

    // Cute little paws / arms (Fox dark-cocoa mittens, Dino stubby front T-rex arms, Cat pink toe beans when raised!)
    let (pl, pr) = if species == PetSpecies::Dino {
        (
            (0.39 + rig.paw_l_offset.0 * 0.6, 0.64 + rig.paw_l_offset.1),
            (0.62 + rig.paw_r_offset.0 * 0.6, 0.64 + rig.paw_r_offset.1),
        )
    } else {
        (
            (0.33 + rig.paw_l_offset.0, 0.66 + rig.paw_l_offset.1),
            (0.67 + rig.paw_r_offset.0, 0.66 + rig.paw_r_offset.1),
        )
    };
    let arm_col = if species == PetSpecies::Fox {
        ctx.col(pal.paw_pad, 1.0)
    } else {
        ctx.col(pal.fur_top, 1.0)
    };
    let (arm_rx, arm_ry) = if species == PetSpecies::Dino {
        (0.042, 0.046)
    } else {
        (0.054, 0.062)
    };
    ctx.ellipse_path(
        target,
        pl.0,
        pl.1,
        arm_rx,
        arm_ry,
        arm_col,
        Some((stroke_w * 0.9, ink)),
    );
    ctx.ellipse_path(
        target,
        pr.0,
        pr.1,
        arm_rx,
        arm_ry,
        arm_col,
        Some((stroke_w * 0.9, ink)),
    );
    if species == PetSpecies::Cat && rig.paw_l_offset.1 < -0.06 {
        ctx.circle(
            target,
            pl.0,
            pl.1 + 0.01,
            0.018,
            ctx.col(pal.inner_ear, 0.95),
        );
        ctx.circle(
            target,
            pr.0,
            pr.1 + 0.01,
            0.018,
            ctx.col(pal.inner_ear, 0.95),
        );
    }

    // Species neck signature: Dog collar + gold bell, Shiba red bandana
    if species == PetSpecies::Dog {
        ctx.stroke_cubic(
            target,
            (0.36, 0.56),
            &[((0.45, 0.61), (0.55, 0.61), (0.64, 0.56))],
            0.052,
            ink,
        );
        ctx.stroke_cubic(
            target,
            (0.36, 0.56),
            &[((0.45, 0.61), (0.55, 0.61), (0.64, 0.56))],
            0.032,
            ctx.col(0xEF4444, 1.0),
        );
        ctx.ellipse_path(
            target,
            0.50,
            0.615,
            0.036,
            0.036,
            ctx.col(0xFACC15, 1.0),
            Some((stroke_w * 0.7, ink)),
        );
    } else if species == PetSpecies::Shiba {
        ctx.fill_and_stroke_cubic(
            target,
            (0.35, 0.55),
            &[
                ((0.46, 0.59), (0.54, 0.59), (0.65, 0.55)),
                ((0.58, 0.64), (0.53, 0.67), (0.50, 0.67)),
                ((0.47, 0.67), (0.42, 0.64), (0.35, 0.55)),
            ],
            ctx.col(0xEF4444, 1.0),
            Some((stroke_w * 0.85, ink)),
        );
        // Classic white karakusa dots on Shiba bandana
        for (dx, dy) in [(0.45, 0.60), (0.55, 0.60), (0.50, 0.635)] {
            ctx.circle(target, dx, dy, 0.011, ctx.col(0xFFFBEB, 0.92));
        }
    }
}
