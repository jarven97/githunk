use crate::model::PetSpecies;
use crate::painter::{DrawCtx, PetDrawTarget};
use crate::rig::{EvaluatedRig, EyeStyle, MouthStyle};
use gpui_kit::Hsla;

use super::*;

pub(super) fn paint_head_and_ears(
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

pub(super) fn paint_face_details(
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
