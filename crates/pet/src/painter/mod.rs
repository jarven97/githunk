pub mod accessories;
pub mod fx;
pub mod species;

use gpui_kit::{
    Background, Bounds, Corners, FillOptions, FillRule, Hsla, LineCap, LineJoin, PathBuilder,
    PathStyle, Pixels, Point, StrokeOptions, Window, fill, linear_color_stop, linear_gradient,
    point, px, rgb, size,
};

use crate::model::{
    PetAccessory, PetMood, PetRepoAlertState, PetScene, PetSpecies, PetStage, PetWeather,
};
use crate::physics::PetPhysicsState;
use crate::rig::{EvaluatedRig, evaluate_rig};
use crate::runtime::{PetFacing, PetMicroAction, PetMotion, PetToy};

#[derive(Clone, Debug)]
pub struct PetRenderParams {
    pub species: PetSpecies,
    pub stage: PetStage,
    pub mood: PetMood,
    pub motion: PetMotion,
    pub micro_action: PetMicroAction,
    pub facing: PetFacing,
    pub accessory: Option<PetAccessory>,
    pub weather: PetWeather,
    pub scene: PetScene,
    pub lightning_flash: bool,
    pub thunder_cowering: bool,
    pub show_weather_fx: bool,
    pub is_dark_theme: bool,
    pub physics: PetPhysicsState,
    pub elapsed_secs: f32,
    pub frame_tick: u32,
    pub opacity: f32,
    pub toy: Option<PetToy>,
    pub toy_rel_offset: Option<(f32, f32)>,
    pub treat_progress: Option<f32>,
    pub trick_progress: f32,
    pub alert_state: PetRepoAlertState,
    pub show_lgtm_stamp: bool,
    pub show_rainbow: bool,
    pub reduced_motion: bool,
}

impl Default for PetRenderParams {
    fn default() -> Self {
        Self {
            species: PetSpecies::Cat,
            stage: PetStage::Baby,
            mood: PetMood::Chill,
            motion: PetMotion::Idle,
            micro_action: PetMicroAction::None,
            facing: PetFacing::Right,
            accessory: None,
            weather: PetWeather::Sunny,
            scene: PetScene::None,
            lightning_flash: false,
            thunder_cowering: false,
            show_weather_fx: false,
            is_dark_theme: false,
            physics: PetPhysicsState::new(),
            elapsed_secs: 0.0,
            frame_tick: 0,
            opacity: 1.0,
            toy: None,
            toy_rel_offset: None,
            treat_progress: None,
            trick_progress: 0.0,
            alert_state: PetRepoAlertState::Normal,
            show_lgtm_stamp: false,
            show_rainbow: false,
            reduced_motion: false,
        }
    }
}

/// Composable 2D affine matrix `[a c tx; b d ty; 0 0 1]` for true hierarchical bones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine2D {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Affine2D {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    /// Constructs a transform that scales around `pivot`, rotates by `angle`,
    /// restores `pivot`, and adds `translate`.
    pub fn from_trs(
        pivot: (f32, f32),
        scale: (f32, f32),
        angle: f32,
        translate: (f32, f32),
    ) -> Self {
        let (sn, cs) = angle.sin_cos();
        let a = cs * scale.0;
        let b = sn * scale.0;
        let c = -sn * scale.1;
        let d = cs * scale.1;
        let tx = pivot.0 + translate.0 - (a * pivot.0 + c * pivot.1);
        let ty = pivot.1 + translate.1 - (b * pivot.0 + d * pivot.1);
        Self { a, b, c, d, tx, ty }
    }

    /// Standard parent * child affine multiplication.
    pub fn compose(self, child: Self) -> Self {
        Self {
            a: self.a * child.a + self.c * child.b,
            b: self.b * child.a + self.d * child.b,
            c: self.a * child.c + self.c * child.d,
            d: self.b * child.c + self.d * child.d,
            tx: self.a * child.tx + self.c * child.ty + self.tx,
            ty: self.b * child.tx + self.d * child.ty + self.ty,
        }
    }

    pub fn apply(self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.tx,
            self.b * x + self.d * y + self.ty,
        )
    }

    pub fn scale_factors(self) -> (f32, f32) {
        (self.a.hypot(self.b), self.c.hypot(self.d))
    }

    pub fn has_rotation(self) -> bool {
        self.b.abs() > 1e-4 || self.c.abs() > 1e-4
    }
}

pub type CubicSegment = ((f32, f32), (f32, f32), (f32, f32));
/// Immediate-mode 2D vector puppet drawing context supporting mirroring, composable
/// hierarchical bone matrices, warm-ink outlines, and linear gradients.
#[derive(Clone, Copy)]
pub struct DrawCtx {
    pub ox: f32,
    pub oy: f32,
    pub s: f32,
    pub flip: bool,
    pub opacity: f32,
    pub is_dark: bool,
    pub transform: Affine2D,
}

impl DrawCtx {
    pub fn new(bounds: Bounds<Pixels>, flip: bool, opacity: f32, is_dark: bool) -> Self {
        let x0 = f32::from(bounds.left());
        let y0 = f32::from(bounds.top());
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        let s = w.min(h).max(1.0);
        let ox = x0 + (w - s) * 0.5;
        let oy = y0 + (h - s) * 0.5;
        Self {
            ox,
            oy,
            s,
            flip,
            opacity: opacity.clamp(0.0, 1.0),
            is_dark,
            transform: Affine2D::IDENTITY,
        }
    }

    pub fn with_transform(
        &self,
        pivot: (f32, f32),
        scale: (f32, f32),
        angle: f32,
        translate: (f32, f32),
    ) -> Self {
        Self {
            transform: self
                .transform
                .compose(Affine2D::from_trs(pivot, scale, angle, translate)),
            ..*self
        }
    }

    pub fn col(&self, hex: u32, alpha: f32) -> Hsla {
        Hsla::from(rgb(hex)).opacity((alpha * self.opacity).clamp(0.0, 1.0))
    }

    pub fn grad(&self, angle_deg: f32, top_hex: u32, bot_hex: u32, alpha: f32) -> Background {
        linear_gradient(
            angle_deg,
            linear_color_stop(self.col(top_hex, alpha), 0.0),
            linear_color_stop(self.col(bot_hex, alpha), 1.0),
        )
    }

    pub fn stroke_px(&self, frac: f32) -> Pixels {
        let min_px = if self.s <= 30.0 { 1.1 } else { 1.25 };
        px((frac * self.s).max(min_px))
    }

    pub fn pt(&self, nx: f32, ny: f32) -> Point<Pixels> {
        let (rx, ry) = self.xform(nx, ny);
        let mx = if self.flip { 1.0 - rx } else { rx };
        point(px(self.ox + mx * self.s), px(self.oy + ry * self.s))
    }

    pub fn raw_pt(&self, nx: f32, ny: f32) -> Point<Pixels> {
        point(px(self.ox + nx * self.s), px(self.oy + ny * self.s))
    }

    pub fn xform(&self, nx: f32, ny: f32) -> (f32, f32) {
        self.transform.apply(nx, ny)
    }

    pub fn oval(&self, window: &mut Window, cx: f32, cy: f32, rx: f32, ry: f32, color: Hsla) {
        if self.transform.has_rotation() {
            self.ellipse_path(window, cx, cy, rx, ry, color, None);
            return;
        }
        let (tcx, tcy) = self.xform(cx, cy);
        let (sx, sy) = self.transform.scale_factors();
        let mx = if self.flip { 1.0 - tcx } else { tcx };
        let px_cx = self.ox + mx * self.s;
        let px_cy = self.oy + tcy * self.s;
        let px_rx = (rx * sx * self.s).max(0.5);
        let px_ry = (ry * sy * self.s).max(0.5);
        let b = Bounds::new(
            point(px(px_cx - px_rx), px(px_cy - px_ry)),
            size(px(px_rx * 2.0), px(px_ry * 2.0)),
        );
        window.paint_quad(fill(b, color).corner_radii(Corners::all(px(px_rx.min(px_ry)))));
    }

    pub fn raw_oval(&self, window: &mut Window, cx: f32, cy: f32, rx: f32, ry: f32, color: Hsla) {
        let px_cx = self.ox + cx * self.s;
        let px_cy = self.oy + cy * self.s;
        let px_rx = (rx * self.s).max(0.5);
        let px_ry = (ry * self.s).max(0.5);
        let b = Bounds::new(
            point(px(px_cx - px_rx), px(px_cy - px_ry)),
            size(px(px_rx * 2.0), px(px_ry * 2.0)),
        );
        window.paint_quad(fill(b, color).corner_radii(Corners::all(px(px_rx.min(px_ry)))));
    }

    pub fn circle(&self, window: &mut Window, cx: f32, cy: f32, r: f32, color: Hsla) {
        self.oval(window, cx, cy, r, r, color);
    }

    pub fn raw_circle(&self, window: &mut Window, cx: f32, cy: f32, r: f32, color: Hsla) {
        self.raw_oval(window, cx, cy, r, r, color);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ellipse_path(
        &self,
        window: &mut Window,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        fill_bg: impl Into<Background>,
        stroke: Option<(f32, Hsla)>,
    ) {
        const K: f32 = 0.552_284_8;
        let kx = rx * K;
        let ky = ry * K;
        let build_path = |builder: &mut PathBuilder| {
            builder.move_to(self.pt(cx, cy - ry));
            builder.cubic_bezier_to(
                self.pt(cx + rx, cy),
                self.pt(cx + kx, cy - ry),
                self.pt(cx + rx, cy - ky),
            );
            builder.cubic_bezier_to(
                self.pt(cx, cy + ry),
                self.pt(cx + rx, cy + ky),
                self.pt(cx + kx, cy + ry),
            );
            builder.cubic_bezier_to(
                self.pt(cx - rx, cy),
                self.pt(cx - kx, cy + ry),
                self.pt(cx - rx, cy + ky),
            );
            builder.cubic_bezier_to(
                self.pt(cx, cy - ry),
                self.pt(cx - rx, cy - ky),
                self.pt(cx - kx, cy - ry),
            );
            builder.close();
        };

        let mut pb = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
            fill_rule: FillRule::NonZero,
        }));
        build_path(&mut pb);
        if let Ok(path) = pb.build() {
            window.paint_path(path, fill_bg);
        }

        if let Some((w_frac, ink)) = stroke {
            let mut sb = PathBuilder::stroke(self.stroke_px(w_frac)).with_style(PathStyle::Stroke(
                StrokeOptions {
                    line_width: f32::from(self.stroke_px(w_frac)),
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    miter_limit: 4.0,
                },
            ));
            build_path(&mut sb);
            if let Ok(path) = sb.build() {
                window.paint_path(path, ink);
            }
        }
    }

    pub fn fill_and_stroke_cubic(
        &self,
        window: &mut Window,
        start: (f32, f32),
        segments: &[CubicSegment],
        fill_bg: impl Into<Background>,
        stroke: Option<(f32, Hsla)>,
    ) {
        let populate = |pb: &mut PathBuilder| {
            pb.move_to(self.pt(start.0, start.1));
            for &(c1, c2, to) in segments {
                pb.cubic_bezier_to(
                    self.pt(to.0, to.1),
                    self.pt(c1.0, c1.1),
                    self.pt(c2.0, c2.1),
                );
            }
            pb.close();
        };

        let mut pb = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
            fill_rule: FillRule::NonZero,
        }));
        populate(&mut pb);
        if let Ok(path) = pb.build() {
            window.paint_path(path, fill_bg);
        }

        if let Some((w_frac, ink)) = stroke {
            let mut sb = PathBuilder::stroke(self.stroke_px(w_frac)).with_style(PathStyle::Stroke(
                StrokeOptions {
                    line_width: f32::from(self.stroke_px(w_frac)),
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    miter_limit: 4.0,
                },
            ));
            populate(&mut sb);
            if let Ok(path) = sb.build() {
                window.paint_path(path, ink);
            }
        }
    }

    pub fn stroke_cubic(
        &self,
        window: &mut Window,
        start: (f32, f32),
        segments: &[CubicSegment],
        w_frac: f32,
        color: Hsla,
    ) {
        let mut sb = PathBuilder::stroke(self.stroke_px(w_frac)).with_style(PathStyle::Stroke(
            StrokeOptions {
                line_width: f32::from(self.stroke_px(w_frac)),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                miter_limit: 4.0,
            },
        ));
        sb.move_to(self.pt(start.0, start.1));
        for &(c1, c2, to) in segments {
            sb.cubic_bezier_to(
                self.pt(to.0, to.1),
                self.pt(c1.0, c1.1),
                self.pt(c2.0, c2.1),
            );
        }
        if let Ok(path) = sb.build() {
            window.paint_path(path, color);
        }
    }

    pub fn stroke_line(
        &self,
        window: &mut Window,
        from: (f32, f32),
        to: (f32, f32),
        w_frac: f32,
        color: Hsla,
    ) {
        let mut sb = PathBuilder::stroke(self.stroke_px(w_frac)).with_style(PathStyle::Stroke(
            StrokeOptions {
                line_width: f32::from(self.stroke_px(w_frac)),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                miter_limit: 4.0,
            },
        ));
        sb.move_to(self.pt(from.0, from.1));
        sb.line_to(self.pt(to.0, to.1));
        if let Ok(path) = sb.build() {
            window.paint_path(path, color);
        }
    }

    pub fn raw_line(
        &self,
        window: &mut Window,
        from: (f32, f32),
        to: (f32, f32),
        w_frac: f32,
        color: Hsla,
    ) {
        let mut sb = PathBuilder::stroke(self.stroke_px(w_frac)).with_style(PathStyle::Stroke(
            StrokeOptions {
                line_width: f32::from(self.stroke_px(w_frac)),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                miter_limit: 4.0,
            },
        ));
        sb.move_to(self.raw_pt(from.0, from.1));
        sb.line_to(self.raw_pt(to.0, to.1));
        if let Ok(path) = sb.build() {
            window.paint_path(path, color);
        }
    }

    pub fn poly(&self, window: &mut Window, pts: &[(f32, f32)], color: Hsla) {
        if let Some((&(fx, fy), rest)) = pts.split_first() {
            let mut path = PathBuilder::fill();
            path.move_to(self.pt(fx, fy));
            for &(x, y) in rest {
                path.line_to(self.pt(x, y));
            }
            path.close();
            if let Ok(built) = path.build() {
                window.paint_path(built, color);
            }
        }
    }
}

/// Shared hierarchical body bone transform used consistently by species and accessory layers.
pub fn body_bone_ctx(ctx: &DrawCtx, rig: &EvaluatedRig) -> DrawCtx {
    ctx.with_transform((0.50, 0.72), rig.body_scale, rig.body_tilt, rig.body_offset)
}

/// Shared hierarchical head bone transform composed onto `body_ctx`.
pub fn head_bone_ctx(body_ctx: &DrawCtx, rig: &EvaluatedRig) -> DrawCtx {
    if rig.lod_mini {
        body_ctx.with_transform(
            (0.50, 0.50),
            (1.16, 1.16),
            rig.head_tilt,
            (rig.head_offset.0, rig.head_offset.1 + 0.04),
        )
    } else if rig.curled_sleep {
        body_ctx.with_transform(
            (0.50, 0.58),
            (0.94, 0.90),
            rig.head_tilt + 0.04,
            (rig.head_offset.0 - 0.06, rig.head_offset.1 + 0.06),
        )
    } else {
        body_ctx.with_transform((0.50, 0.44), (1.0, 1.0), rig.head_tilt, rig.head_offset)
    }
}

/// Master layered painter for the 2D skeletal vector puppet, accessories, scenes, and FX.
pub fn paint_pet_scene(params: &PetRenderParams, bounds: Bounds<Pixels>, window: &mut Window) {
    if params.species == PetSpecies::None {
        return;
    }

    let side = f32::from(bounds.size.width)
        .min(f32::from(bounds.size.height))
        .max(1.0);
    let rig: EvaluatedRig = evaluate_rig(
        params.species,
        params.motion,
        params.micro_action,
        params.mood,
        &params.physics,
        params.elapsed_secs,
        side,
        params.thunder_cowering,
        params.treat_progress,
        params.trick_progress,
    );

    let ctx = DrawCtx::new(
        bounds,
        params.facing == PetFacing::Left,
        params.opacity,
        params.is_dark_theme,
    );

    // 1. Soft grounded contact shadow (scales dynamically with jump height)
    if !rig.lod_mini {
        let shadow_col = if params.is_dark_theme {
            ctx.col(0x020617, rig.shadow_opacity * 1.35)
        } else {
            ctx.col(0x334155, rig.shadow_opacity)
        };
        ctx.raw_oval(
            window,
            0.50,
            0.89,
            0.24 * rig.shadow_scale,
            0.048 * rig.shadow_scale,
            shadow_col,
        );
    }

    // 2. Back stage scene / stage aura
    fx::paint_back_stage_fx(&ctx, params, &rig, window);

    // 3. Back accessory layer (Cape)
    if let Some(acc) = params.accessory {
        accessories::paint_back_accessory(&ctx, acc, params, &rig, window);
    }

    // 4-8. Species skeletal puppet (tail -> body/limbs -> collar -> head/ears -> eyes/mouth)
    species::paint_species_puppet(&ctx, params, &rig, window);

    // 9. Front accessory layer (Scarf, Goggles, Crown, StarHat, Halo, CoffeeCup)
    if let Some(acc) = params.accessory {
        accessories::paint_front_accessory(&ctx, acc, params, &rig, window);
    }

    // 10. Foreground particles & weather umbrella/rain/snow
    fx::paint_front_fx_and_weather(&ctx, params, &rig, window);
}
