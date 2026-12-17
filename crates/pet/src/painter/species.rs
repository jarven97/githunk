use gpui_kit::Hsla;

use crate::model::PetSpecies;
use crate::painter::{DrawCtx, PetDrawTarget, PetRenderParams, body_bone_ctx, head_bone_ctx};
use crate::rig::{EvaluatedRig, EyeStyle, MouthStyle};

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

fn paint_head_and_ears(
    species: PetSpecies,
    ctx: &DrawCtx,
    rig: &EvaluatedRig,
    pal: &SpeciesPalette,
    stroke_w: f32,
    ink: Hsla,
    target: &mut dyn PetDrawTarget,
) {
    let fur_grad = ctx.grad(180.0, pal.fur_top, pal.fur_bot, 1.0);
    let inner_col = ctx.col(pal.inner_ear, 1.0);

    // 1. Ears behind/around head (with spring-driven ear angles!)
    match species {
        PetSpecies::Cat | PetSpecies::Fox | PetSpecies::Shiba => {
            let (ear_h, ear_w) = match species {
                PetSpecies::Fox => (0.16, 0.088),
                PetSpecies::Shiba => (0.125, 0.080),
                _ => (0.135, 0.084),
            };
            for (is_left, base_x, angle_off) in [
                (true, 0.34f32, -rig.ear_l_angle * 0.55),
                (false, 0.66f32, rig.ear_r_angle * 0.55),
            ] {
                let sign = if is_left { -1.0 } else { 1.0 };
                let e_ctx = ctx.with_transform((base_x, 0.28), (1.0, 1.0), angle_off, (0.0, 0.0));
                let tip_x = base_x + sign * 0.03;
                let tip_y = 0.26 - ear_h;
                let outer_x = base_x + sign * ear_w;
                let inner_x = base_x - sign * (ear_w * 0.72);
                e_ctx.fill_and_stroke_cubic(
                    target,
                    (inner_x, 0.28),
                    &[
                        (
                            (inner_x + sign * 0.01, 0.20),
                            (tip_x - sign * 0.02, tip_y + 0.01),
                            (tip_x, tip_y),
                        ),
                        (
                            (tip_x + sign * 0.03, tip_y + 0.01),
                            (outer_x + sign * 0.01, 0.21),
                            (outer_x, 0.31),
                        ),
                        (
                            (base_x + sign * 0.02, 0.32),
                            (inner_x, 0.31),
                            (inner_x, 0.28),
                        ),
                    ],
                    if species == PetSpecies::Fox {
                        e_ctx.grad(180.0, pal.accent, pal.fur_top, 1.0)
                    } else {
                        fur_grad
                    },
                    Some((stroke_w, ink)),
                );
                // Soft inner ear tuft
                e_ctx.fill_and_stroke_cubic(
                    target,
                    (inner_x + sign * 0.022, 0.275),
                    &[
                        (
                            (tip_x - sign * 0.008, tip_y + 0.04),
                            (tip_x + sign * 0.004, tip_y + 0.04),
                            (tip_x, tip_y + 0.04),
                        ),
                        (
                            (outer_x - sign * 0.018, 0.23),
                            (outer_x - sign * 0.020, 0.28),
                            (outer_x - sign * 0.025, 0.295),
                        ),
                        (
                            (base_x, 0.295),
                            (inner_x + sign * 0.022, 0.29),
                            (inner_x + sign * 0.022, 0.275),
                        ),
                    ],
                    inner_col,
                    None,
                );
            }
        }
        PetSpecies::Dog => {
            // Soft floppy caramel ears swinging with secondary lag
            for (is_left, base_x, angle_off) in [
                (true, 0.28f32, -rig.ear_l_angle * 0.75 - 0.08),
                (false, 0.72f32, rig.ear_r_angle * 0.75 + 0.08),
            ] {
                let sign = if is_left { -1.0 } else { 1.0 };
                let e_ctx = ctx.with_transform((base_x, 0.30), (1.0, 1.0), angle_off, (0.0, 0.0));
                e_ctx.fill_and_stroke_cubic(
                    target,
                    (base_x, 0.27),
                    &[
                        (
                            (base_x + sign * 0.11, 0.29),
                            (base_x + sign * 0.13, 0.44),
                            (base_x + sign * 0.08, 0.49),
                        ),
                        (
                            (base_x + sign * 0.04, 0.52),
                            (base_x - sign * 0.02, 0.47),
                            (base_x - sign * 0.01, 0.37),
                        ),
                        (
                            (base_x - sign * 0.01, 0.32),
                            (base_x - sign * 0.01, 0.28),
                            (base_x, 0.27),
                        ),
                    ],
                    e_ctx.grad(180.0, pal.accent, pal.inner_ear, 1.0),
                    Some((stroke_w, ink)),
                );
            }
        }
        PetSpecies::Dino => {
            // Rounded emerald-to-butter dorsal spikes along head crest
            for (sx, sy, r) in [
                (0.45, 0.17, 0.042),
                (0.35, 0.22, 0.038),
                (0.29, 0.32, 0.034),
            ] {
                ctx.ellipse_path(
                    target,
                    sx,
                    sy,
                    r,
                    r,
                    ctx.col(pal.accent, 1.0),
                    Some((stroke_w * 0.85, ink)),
                );
            }
        }
        PetSpecies::None => {}
    }

    // 2. Squishy mochi head silhouette (species-distinct cheeks & snout)
    match species {
        PetSpecies::Dino => {
            // Chubby rounded baby-dino head with gentle forward snout curve
            ctx.fill_and_stroke_cubic(
                target,
                (0.50, 0.19),
                &[
                    ((0.68, 0.19), (0.77, 0.31), (0.76, 0.42)),
                    ((0.75, 0.53), (0.64, 0.57), (0.50, 0.57)),
                    ((0.35, 0.57), (0.27, 0.50), (0.27, 0.39)),
                    ((0.27, 0.26), (0.35, 0.19), (0.50, 0.19)),
                ],
                fur_grad,
                Some((stroke_w, ink)),
            );
        }
        PetSpecies::Shiba => {
            // Extra-squishy wide mochi cheeks
            ctx.fill_and_stroke_cubic(
                target,
                (0.50, 0.20),
                &[
                    ((0.67, 0.20), (0.76, 0.31), (0.77, 0.42)),
                    ((0.78, 0.53), (0.66, 0.57), (0.50, 0.57)),
                    ((0.34, 0.57), (0.22, 0.53), (0.23, 0.42)),
                    ((0.24, 0.31), (0.33, 0.20), (0.50, 0.20)),
                ],
                fur_grad,
                Some((stroke_w, ink)),
            );
        }
        _ => {
            // Soft storybook rounded head with plump lower cheeks
            ctx.fill_and_stroke_cubic(
                target,
                (0.50, 0.20),
                &[
                    ((0.66, 0.20), (0.74, 0.30), (0.74, 0.41)),
                    ((0.74, 0.52), (0.64, 0.57), (0.50, 0.57)),
                    ((0.36, 0.57), (0.26, 0.52), (0.26, 0.41)),
                    ((0.26, 0.30), (0.34, 0.20), (0.50, 0.20)),
                ],
                fur_grad,
                Some((stroke_w, ink)),
            );
        }
    }

    // 3. Species-specific head markings & fur patterns
    match species {
        PetSpecies::Cat => {
            // Cream muzzle & chin patch
            ctx.ellipse_path(
                target,
                0.50,
                0.48,
                0.125,
                0.072,
                ctx.col(pal.belly, 0.94),
                None,
            );
            // Tabby forehead stripes (3 soft strokes)
            let stripe = ctx.col(pal.accent, 0.85);
            ctx.stroke_line(target, (0.50, 0.215), (0.50, 0.275), 0.022, stripe);
            ctx.stroke_line(target, (0.445, 0.225), (0.455, 0.272), 0.019, stripe);
            ctx.stroke_line(target, (0.555, 0.225), (0.545, 0.272), 0.019, stripe);
        }
        PetSpecies::Dog => {
            // Fluffy top puppy head tuft + cream muzzle
            ctx.fill_and_stroke_cubic(
                target,
                (0.45, 0.20),
                &[
                    ((0.46, 0.14), (0.52, 0.13), (0.53, 0.18)),
                    ((0.56, 0.16), (0.58, 0.19), (0.55, 0.21)),
                    ((0.50, 0.21), (0.47, 0.21), (0.45, 0.20)),
                ],
                ctx.col(pal.fur_top, 1.0),
                Some((stroke_w * 0.8, ink)),
            );
            ctx.ellipse_path(
                target,
                0.50,
                0.47,
                0.125,
                0.075,
                ctx.col(pal.belly, 0.94),
                None,
            );
        }
        PetSpecies::Fox => {
            // Iconic wide fluffy white fox cheeks with soft side-tuft silhouette
            ctx.fill_and_stroke_cubic(
                target,
                (0.24, 0.42),
                &[
                    ((0.35, 0.40), (0.43, 0.42), (0.50, 0.40)),
                    ((0.57, 0.42), (0.65, 0.40), (0.76, 0.42)),
                    ((0.77, 0.46), (0.74, 0.49), (0.72, 0.50)),
                    ((0.71, 0.53), (0.62, 0.56), (0.50, 0.56)),
                    ((0.38, 0.56), (0.29, 0.53), (0.28, 0.50)),
                    ((0.26, 0.49), (0.23, 0.46), (0.24, 0.42)),
                ],
                ctx.col(pal.belly, 0.96),
                None,
            );
        }
        PetSpecies::Shiba => {
            // Cream Shiba urajiro face mask + expressive maro eyebrow dots!
            ctx.fill_and_stroke_cubic(
                target,
                (0.26, 0.44),
                &[
                    ((0.37, 0.41), (0.45, 0.41), (0.50, 0.39)),
                    ((0.55, 0.41), (0.63, 0.41), (0.74, 0.44)),
                    ((0.74, 0.53), (0.64, 0.56), (0.50, 0.56)),
                    ((0.36, 0.56), (0.26, 0.53), (0.26, 0.44)),
                ],
                ctx.col(pal.belly, 0.97),
                None,
            );
            let brow_y = 0.32 - rig.eyebrow_lift * 0.025;
            ctx.oval(target, 0.40, brow_y, 0.034, 0.024, ctx.col(pal.belly, 0.98));
            ctx.oval(target, 0.60, brow_y, 0.034, 0.024, ctx.col(pal.belly, 0.98));
        }
        PetSpecies::Dino | PetSpecies::None => {}
    }

    // Soft top-of-head sheen highlight for squishy vinyl/storybook depth
    if !rig.lod_mini {
        ctx.stroke_cubic(
            target,
            (0.39, 0.235),
            &[((0.45, 0.215), (0.55, 0.215), (0.61, 0.235))],
            0.018,
            ctx.col(0xFFFFFF, 0.24),
        );
    }
    if species == PetSpecies::Cat && !rig.lod_mini {
        ctx.stroke_cubic(
            target,
            (0.255, 0.405),
            &[((0.240, 0.425), (0.242, 0.450), (0.258, 0.468))],
            0.014,
            ctx.col(pal.ink, 0.35),
        );
        ctx.stroke_cubic(
            target,
            (0.745, 0.405),
            &[((0.760, 0.425), (0.758, 0.450), (0.742, 0.468))],
            0.014,
            ctx.col(pal.ink, 0.35),
        );
    }
}

fn paint_face_details(
    species: PetSpecies,
    ctx: &DrawCtx,
    rig: &EvaluatedRig,
    pal: &SpeciesPalette,
    stroke_w: f32,
    ink: Hsla,
    target: &mut dyn PetDrawTarget,
) {
    let eye_y = 0.395;
    let eye_lx = 0.39;
    let eye_rx = 0.61;
    let eye_col = ctx.col(0x2D1B14, 1.0);
    let white = ctx.col(0xFFFFFF, 1.0);

    // 1. Airbrushed rosy cheek blush (soft layered glow)
    let blush_alpha = (rig.blush_intensity * 0.55).clamp(0.18, 0.65);
    ctx.oval(
        target,
        0.315,
        0.455,
        0.050,
        0.029,
        ctx.col(pal.blush, blush_alpha),
    );
    ctx.oval(
        target,
        0.685,
        0.455,
        0.050,
        0.029,
        ctx.col(pal.blush, blush_alpha),
    );
    if rig.blush_intensity > 0.85 && !rig.lod_mini {
        let line_c = ctx.col(0xFB7185, 0.55);
        ctx.stroke_line(target, (0.295, 0.45), (0.315, 0.465), 0.009, line_c);
        ctx.stroke_line(target, (0.315, 0.45), (0.335, 0.465), 0.009, line_c);
        ctx.stroke_line(target, (0.665, 0.45), (0.685, 0.465), 0.009, line_c);
        ctx.stroke_line(target, (0.685, 0.45), (0.705, 0.465), 0.009, line_c);
    }

    // 2. Soulful Eyes (with look-at pupils, physiological blink, and 7 expressive styles)
    let effective_eye = if rig.blink > 0.65 && rig.eye_style == EyeStyle::Sparkle {
        EyeStyle::HappyArc
    } else {
        rig.eye_style
    };

    match effective_eye {
        EyeStyle::Sparkle | EyeStyle::Startled => {
            let open_scale = if effective_eye == EyeStyle::Startled {
                1.14
            } else {
                (1.0 - rig.blink * 0.85).clamp(0.15, 1.0)
            };
            let rx = if rig.lod_mini { 0.056 } else { 0.048 };
            let ry = (if rig.lod_mini { 0.062 } else { 0.056 }) * open_scale;

            for cx in [eye_lx, eye_rx] {
                let lx = cx + rig.look_offset.0;
                let ly = eye_y + rig.look_offset.1;
                // Deep warm-chocolate iris
                ctx.ellipse_path(target, lx, ly, rx, ry, eye_col, None);
                if open_scale > 0.45 {
                    // Warm bottom iris crescent reflection
                    ctx.oval(
                        target,
                        lx,
                        ly + ry * 0.42,
                        rx * 0.55,
                        ry * 0.24,
                        ctx.col(0xC27D54, 0.55),
                    );
                    // Main bright catchlight + secondary tiny sparkle
                    ctx.circle(target, lx - rx * 0.30, ly - ry * 0.32, rx * 0.34, white);
                    if !rig.lod_mini {
                        ctx.circle(
                            target,
                            lx + rx * 0.28,
                            ly + ry * 0.22,
                            rx * 0.16,
                            ctx.col(0xFFFFFF, 0.88),
                        );
                    }
                }
            }
        }
        EyeStyle::HappyArc => {
            for cx in [eye_lx, eye_rx] {
                ctx.stroke_cubic(
                    target,
                    (cx - 0.048, eye_y + 0.012),
                    &[(
                        (cx - 0.022, eye_y - 0.036),
                        (cx + 0.022, eye_y - 0.036),
                        (cx + 0.048, eye_y + 0.012),
                    )],
                    stroke_w * 0.92,
                    eye_col,
                );
            }
        }
        EyeStyle::Sleepy => {
            for cx in [eye_lx, eye_rx] {
                ctx.stroke_cubic(
                    target,
                    (cx - 0.046, eye_y - 0.002),
                    &[(
                        (cx - 0.018, eye_y + 0.026),
                        (cx + 0.018, eye_y + 0.026),
                        (cx + 0.046, eye_y - 0.002),
                    )],
                    stroke_w * 0.88,
                    eye_col,
                );
            }
        }
        EyeStyle::Starry => {
            for cx in [eye_lx, eye_rx] {
                let lx = cx + rig.look_offset.0 * 0.5;
                let ly = eye_y + rig.look_offset.1 * 0.5;
                ctx.ellipse_path(target, lx, ly, 0.050, 0.056, eye_col, None);
                let r = 0.034;
                ctx.poly(
                    target,
                    &[
                        (lx, ly - r),
                        (lx + r * 0.32, ly - r * 0.32),
                        (lx + r, ly),
                        (lx + r * 0.32, ly + r * 0.32),
                        (lx, ly + r),
                        (lx - r * 0.32, ly + r * 0.32),
                        (lx - r, ly),
                        (lx - r * 0.32, ly - r * 0.32),
                    ],
                    ctx.col(0xFEF08A, 0.98),
                );
            }
        }
        EyeStyle::Dizzy => {
            for cx in [eye_lx, eye_rx] {
                ctx.stroke_line(
                    target,
                    (cx - 0.035, eye_y - 0.032),
                    (cx + 0.035, eye_y + 0.032),
                    stroke_w * 0.85,
                    eye_col,
                );
                ctx.stroke_line(
                    target,
                    (cx + 0.035, eye_y - 0.032),
                    (cx - 0.035, eye_y + 0.032),
                    stroke_w * 0.85,
                    eye_col,
                );
            }
        }
        EyeStyle::Cool => {
            // Cute retro round beach sunglasses
            let frame_col = ctx.col(0xF59E0B, 1.0);
            let lens_bg = ctx.grad(135.0, 0x334155, 0x0F172A, 0.96);
            ctx.stroke_line(
                target,
                (0.45, eye_y - 0.01),
                (0.55, eye_y - 0.01),
                0.020,
                frame_col,
            );
            for cx in [eye_lx, eye_rx] {
                ctx.ellipse_path(
                    target,
                    cx,
                    eye_y,
                    0.072,
                    0.056,
                    lens_bg,
                    Some((0.018, frame_col)),
                );
                ctx.stroke_line(
                    target,
                    (cx - 0.036, eye_y - 0.022),
                    (cx - 0.010, eye_y + 0.012),
                    0.012,
                    ctx.col(0xFFFFFF, 0.45),
                );
            }
        }
    }

    // 3. Cute button/triangle nose
    let nose_y = 0.445;
    if species == PetSpecies::Cat {
        ctx.poly(
            target,
            &[
                (0.476, nose_y - 0.010),
                (0.524, nose_y - 0.010),
                (0.50, nose_y + 0.014),
            ],
            ctx.col(pal.nose, 1.0),
        );
    } else if species == PetSpecies::Dino {
        // Two tiny dino nostril dots
        ctx.circle(target, 0.475, nose_y - 0.01, 0.010, ctx.col(pal.nose, 0.75));
        ctx.circle(target, 0.525, nose_y - 0.01, 0.010, ctx.col(pal.nose, 0.75));
    } else {
        ctx.oval(target, 0.50, nose_y, 0.026, 0.018, ctx.col(pal.nose, 1.0));
        ctx.circle(
            target,
            0.492,
            nose_y - 0.005,
            0.006,
            ctx.col(0xFFFFFF, 0.65),
        );
    }

    // 4. Mouth expression
    let mouth_y = 0.478;
    let m_stroke = stroke_w * 0.78;
    match rig.mouth_style {
        MouthStyle::CatW => {
            ctx.stroke_cubic(
                target,
                (0.455, mouth_y - 0.002),
                &[(
                    (0.470, mouth_y + 0.020),
                    (0.492, mouth_y + 0.016),
                    (0.50, mouth_y - 0.002),
                )],
                m_stroke,
                ink,
            );
            ctx.stroke_cubic(
                target,
                (0.50, mouth_y - 0.002),
                &[(
                    (0.508, mouth_y + 0.016),
                    (0.530, mouth_y + 0.020),
                    (0.545, mouth_y - 0.002),
                )],
                m_stroke,
                ink,
            );
        }
        MouthStyle::HappySmile => {
            ctx.stroke_cubic(
                target,
                (0.462, mouth_y - 0.004),
                &[(
                    (0.482, mouth_y + 0.022),
                    (0.518, mouth_y + 0.022),
                    (0.538, mouth_y - 0.004),
                )],
                m_stroke,
                ink,
            );
        }
        MouthStyle::OpenHappy => {
            ctx.fill_and_stroke_cubic(
                target,
                (0.456, mouth_y - 0.006),
                &[
                    (
                        (0.482, mouth_y + 0.042),
                        (0.518, mouth_y + 0.042),
                        (0.544, mouth_y - 0.006),
                    ),
                    (
                        (0.515, mouth_y - 0.004),
                        (0.485, mouth_y - 0.004),
                        (0.456, mouth_y - 0.006),
                    ),
                ],
                ctx.col(0xFB7185, 0.96),
                Some((m_stroke * 0.85, ink)),
            );
            // Dino cute tiny tooth!
            if species == PetSpecies::Dino {
                ctx.poly(
                    target,
                    &[
                        (0.486, mouth_y - 0.003),
                        (0.502, mouth_y - 0.003),
                        (0.494, mouth_y + 0.014),
                    ],
                    white,
                );
            }
        }
        MouthStyle::TongueOut => {
            ctx.ellipse_path(
                target,
                0.50,
                mouth_y + 0.018,
                0.024,
                0.026,
                ctx.col(0xFF7A9C, 1.0),
                Some((m_stroke * 0.75, ink)),
            );
            ctx.stroke_cubic(
                target,
                (0.460, mouth_y - 0.004),
                &[(
                    (0.482, mouth_y + 0.018),
                    (0.518, mouth_y + 0.018),
                    (0.540, mouth_y - 0.004),
                )],
                m_stroke,
                ink,
            );
        }
        MouthStyle::Yawn | MouthStyle::SurprisedO => {
            let ry = if rig.mouth_style == MouthStyle::Yawn {
                0.026
            } else {
                0.020
            };
            ctx.ellipse_path(
                target,
                0.50,
                mouth_y + 0.012,
                0.022,
                ry,
                ctx.col(0xFB7185, 0.95),
                Some((m_stroke * 0.85, ink)),
            );
        }
        MouthStyle::Sleeping => {
            ctx.stroke_cubic(
                target,
                (0.482, mouth_y + 0.004),
                &[(
                    (0.494, mouth_y + 0.014),
                    (0.506, mouth_y + 0.014),
                    (0.518, mouth_y + 0.004),
                )],
                m_stroke * 0.85,
                ink,
            );
        }
    }

    // 5. Delicate cat whiskers (standard LOD)
    if species == PetSpecies::Cat && !rig.lod_mini {
        let w_col = ctx.col(pal.ink, 0.45);
        for (y0, y1) in [(0.435, 0.425), (0.462, 0.470)] {
            ctx.stroke_line(target, (0.29, y0), (0.21, y1), 0.010, w_col);
            ctx.stroke_line(target, (0.71, y0), (0.79, y1), 0.010, w_col);
        }
    }
}
