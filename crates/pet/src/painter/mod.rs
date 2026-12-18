pub mod accessories;
pub mod fx;
pub mod species;

use gpui_kit::{
    Background, Bounds, Corners, FillOptions, FillRule, Hsla, LineCap, LineJoin, PathBuilder,
    PathStyle, Pixels, Point, StrokeOptions, Window, fill, linear_color_stop, linear_gradient,
    point, px, rgb, size,
};

use crate::model::{
    PetAccessory, PetMood, PetRepoAlertState, PetRoutineActivity, PetScene, PetSpecies, PetStage,
    PetWeather,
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
    pub routine: Option<PetRoutineActivity>,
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
            routine: None,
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

/// Backend-agnostic fill style for vector pet drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PetFill {
    Solid(Hsla),
    LinearGradient {
        angle_deg: f32,
        top: Hsla,
        bottom: Hsla,
    },
}

impl From<Hsla> for PetFill {
    fn from(color: Hsla) -> Self {
        Self::Solid(color)
    }
}

/// Vector path segment in logical pixels relative to the pet canvas origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PetPathSegment {
    LineTo(f32, f32),
    CubicTo {
        ctrl1: (f32, f32),
        ctrl2: (f32, f32),
        to: (f32, f32),
    },
}

/// Backend-agnostic 2D drawing target used by `crates/pet::painter`.
///
/// Coordinates are in logical pixels relative to the target canvas top-left.
pub trait PetDrawTarget {
    fn fill_oval(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, fill: PetFill);
    fn fill_path(
        &mut self,
        start: (f32, f32),
        segments: &[PetPathSegment],
        closed: bool,
        fill: PetFill,
    );
    fn stroke_path(
        &mut self,
        start: (f32, f32),
        segments: &[PetPathSegment],
        closed: bool,
        width: f32,
        color: Hsla,
    );
}

fn pet_fill_to_background(fill_style: PetFill) -> Background {
    match fill_style {
        PetFill::Solid(color) => color.into(),
        PetFill::LinearGradient {
            angle_deg,
            top,
            bottom,
        } => linear_gradient(
            angle_deg,
            linear_color_stop(top, 0.0),
            linear_color_stop(bottom, 1.0),
        ),
    }
}

struct GpuiWindowDrawTarget<'a> {
    window: &'a mut Window,
    origin_x: f32,
    origin_y: f32,
}

impl GpuiWindowDrawTarget<'_> {
    fn pt(&self, p: (f32, f32)) -> Point<Pixels> {
        point(px(self.origin_x + p.0), px(self.origin_y + p.1))
    }

    fn populate_path(
        &self,
        pb: &mut PathBuilder,
        start: (f32, f32),
        segments: &[PetPathSegment],
        closed: bool,
    ) {
        pb.move_to(self.pt(start));
        for &seg in segments {
            match seg {
                PetPathSegment::LineTo(x, y) => pb.line_to(self.pt((x, y))),
                PetPathSegment::CubicTo { ctrl1, ctrl2, to } => {
                    pb.cubic_bezier_to(self.pt(to), self.pt(ctrl1), self.pt(ctrl2));
                }
            }
        }
        if closed {
            pb.close();
        }
    }
}

impl PetDrawTarget for GpuiWindowDrawTarget<'_> {
    fn fill_oval(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, fill_style: PetFill) {
        let b = Bounds::new(
            point(px(self.origin_x + cx - rx), px(self.origin_y + cy - ry)),
            size(px(rx * 2.0), px(ry * 2.0)),
        );
        self.window.paint_quad(
            fill(b, pet_fill_to_background(fill_style)).corner_radii(Corners::all(px(rx.min(ry)))),
        );
    }

    fn fill_path(
        &mut self,
        start: (f32, f32),
        segments: &[PetPathSegment],
        closed: bool,
        fill_style: PetFill,
    ) {
        let mut pb = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
            fill_rule: FillRule::NonZero,
        }));
        self.populate_path(&mut pb, start, segments, closed);
        if let Ok(path) = pb.build() {
            self.window
                .paint_path(path, pet_fill_to_background(fill_style));
        }
    }

    fn stroke_path(
        &mut self,
        start: (f32, f32),
        segments: &[PetPathSegment],
        closed: bool,
        width: f32,
        color: Hsla,
    ) {
        let mut sb = PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
            line_width: width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            miter_limit: 4.0,
        }));
        self.populate_path(&mut sb, start, segments, closed);
        if let Ok(path) = sb.build() {
            self.window.paint_path(path, color);
        }
    }
}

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
        Self::new_sized(
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
            flip,
            opacity,
            is_dark,
        )
    }

    pub fn new_sized(width: f32, height: f32, flip: bool, opacity: f32, is_dark: bool) -> Self {
        let s = width.min(height).max(1.0);
        let ox = (width - s) * 0.5;
        let oy = (height - s) * 0.5;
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

    pub fn grad(&self, angle_deg: f32, top_hex: u32, bot_hex: u32, alpha: f32) -> PetFill {
        PetFill::LinearGradient {
            angle_deg,
            top: self.col(top_hex, alpha),
            bottom: self.col(bot_hex, alpha),
        }
    }

    pub fn stroke_px(&self, frac: f32) -> f32 {
        let min_px = if self.s <= 30.0 { 1.1 } else { 1.25 };
        (frac * self.s).max(min_px)
    }

    pub fn pt(&self, nx: f32, ny: f32) -> (f32, f32) {
        let (rx, ry) = self.xform(nx, ny);
        let mx = if self.flip { 1.0 - rx } else { rx };
        (self.ox + mx * self.s, self.oy + ry * self.s)
    }

    pub fn raw_pt(&self, nx: f32, ny: f32) -> (f32, f32) {
        (self.ox + nx * self.s, self.oy + ny * self.s)
    }

    pub fn xform(&self, nx: f32, ny: f32) -> (f32, f32) {
        self.transform.apply(nx, ny)
    }

    pub fn oval(
        &self,
        target: &mut dyn PetDrawTarget,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        color: Hsla,
    ) {
        if self.transform.has_rotation() {
            self.ellipse_path(target, cx, cy, rx, ry, color, None);
            return;
        }
        let (tcx, tcy) = self.xform(cx, cy);
        let (sx, sy) = self.transform.scale_factors();
        let mx = if self.flip { 1.0 - tcx } else { tcx };
        let px_cx = self.ox + mx * self.s;
        let px_cy = self.oy + tcy * self.s;
        let px_rx = (rx * sx * self.s).max(0.5);
        let px_ry = (ry * sy * self.s).max(0.5);
        target.fill_oval(px_cx, px_cy, px_rx, px_ry, PetFill::Solid(color));
    }

    pub fn raw_oval(
        &self,
        target: &mut dyn PetDrawTarget,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        color: Hsla,
    ) {
        let px_cx = self.ox + cx * self.s;
        let px_cy = self.oy + cy * self.s;
        let px_rx = (rx * self.s).max(0.5);
        let px_ry = (ry * self.s).max(0.5);
        target.fill_oval(px_cx, px_cy, px_rx, px_ry, PetFill::Solid(color));
    }

    pub fn circle(&self, target: &mut dyn PetDrawTarget, cx: f32, cy: f32, r: f32, color: Hsla) {
        self.oval(target, cx, cy, r, r, color);
    }

    pub fn raw_circle(
        &self,
        target: &mut dyn PetDrawTarget,
        cx: f32,
        cy: f32,
        r: f32,
        color: Hsla,
    ) {
        self.raw_oval(target, cx, cy, r, r, color);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ellipse_path(
        &self,
        target: &mut dyn PetDrawTarget,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        fill_bg: impl Into<PetFill>,
        stroke: Option<(f32, Hsla)>,
    ) {
        const K: f32 = 0.552_284_8;
        let kx = rx * K;
        let ky = ry * K;
        let start = self.pt(cx, cy - ry);
        let segments = [
            PetPathSegment::CubicTo {
                ctrl1: self.pt(cx + kx, cy - ry),
                ctrl2: self.pt(cx + rx, cy - ky),
                to: self.pt(cx + rx, cy),
            },
            PetPathSegment::CubicTo {
                ctrl1: self.pt(cx + rx, cy + ky),
                ctrl2: self.pt(cx + kx, cy + ry),
                to: self.pt(cx, cy + ry),
            },
            PetPathSegment::CubicTo {
                ctrl1: self.pt(cx - kx, cy + ry),
                ctrl2: self.pt(cx - rx, cy + ky),
                to: self.pt(cx - rx, cy),
            },
            PetPathSegment::CubicTo {
                ctrl1: self.pt(cx - rx, cy - ky),
                ctrl2: self.pt(cx - kx, cy - ry),
                to: self.pt(cx, cy - ry),
            },
        ];

        target.fill_path(start, &segments, true, fill_bg.into());
        if let Some((w_frac, ink)) = stroke {
            target.stroke_path(start, &segments, true, self.stroke_px(w_frac), ink);
        }
    }

    pub fn fill_and_stroke_cubic(
        &self,
        target: &mut dyn PetDrawTarget,
        start: (f32, f32),
        segments: &[CubicSegment],
        fill_bg: impl Into<PetFill>,
        stroke: Option<(f32, Hsla)>,
    ) {
        let start_px = self.pt(start.0, start.1);
        let segs: Vec<PetPathSegment> = segments
            .iter()
            .map(|&(c1, c2, to)| PetPathSegment::CubicTo {
                ctrl1: self.pt(c1.0, c1.1),
                ctrl2: self.pt(c2.0, c2.1),
                to: self.pt(to.0, to.1),
            })
            .collect();

        target.fill_path(start_px, &segs, true, fill_bg.into());
        if let Some((w_frac, ink)) = stroke {
            target.stroke_path(start_px, &segs, true, self.stroke_px(w_frac), ink);
        }
    }

    pub fn stroke_cubic(
        &self,
        target: &mut dyn PetDrawTarget,
        start: (f32, f32),
        segments: &[CubicSegment],
        w_frac: f32,
        color: Hsla,
    ) {
        let start_px = self.pt(start.0, start.1);
        let segs: Vec<PetPathSegment> = segments
            .iter()
            .map(|&(c1, c2, to)| PetPathSegment::CubicTo {
                ctrl1: self.pt(c1.0, c1.1),
                ctrl2: self.pt(c2.0, c2.1),
                to: self.pt(to.0, to.1),
            })
            .collect();
        target.stroke_path(start_px, &segs, false, self.stroke_px(w_frac), color);
    }

    pub fn stroke_line(
        &self,
        target: &mut dyn PetDrawTarget,
        from: (f32, f32),
        to: (f32, f32),
        w_frac: f32,
        color: Hsla,
    ) {
        let start = self.pt(from.0, from.1);
        let end = self.pt(to.0, to.1);
        let seg = [PetPathSegment::LineTo(end.0, end.1)];
        target.stroke_path(start, &seg, false, self.stroke_px(w_frac), color);
    }

    pub fn raw_line(
        &self,
        target: &mut dyn PetDrawTarget,
        from: (f32, f32),
        to: (f32, f32),
        w_frac: f32,
        color: Hsla,
    ) {
        let start = self.raw_pt(from.0, from.1);
        let end = self.raw_pt(to.0, to.1);
        let seg = [PetPathSegment::LineTo(end.0, end.1)];
        target.stroke_path(start, &seg, false, self.stroke_px(w_frac), color);
    }

    pub fn poly(&self, target: &mut dyn PetDrawTarget, pts: &[(f32, f32)], color: Hsla) {
        if let Some((&(fx, fy), rest)) = pts.split_first() {
            let start = self.pt(fx, fy);
            let segs: Vec<PetPathSegment> = rest
                .iter()
                .map(|&(x, y)| {
                    let p = self.pt(x, y);
                    PetPathSegment::LineTo(p.0, p.1)
                })
                .collect();
            target.fill_path(start, &segs, true, PetFill::Solid(color));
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

pub(crate) fn paint_standalone_toy_with_window(
    species: PetSpecies,
    spin: f32,
    is_dark: bool,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let mut target = GpuiWindowDrawTarget {
        window,
        origin_x: f32::from(bounds.left()),
        origin_y: f32::from(bounds.top()),
    };
    fx::paint_standalone_toy_to(
        species,
        spin,
        is_dark,
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
        &mut target,
    );
}

/// Master layered painter for the 2D skeletal vector puppet, accessories, scenes, and FX.
pub fn paint_pet_scene(params: &PetRenderParams, bounds: Bounds<Pixels>, window: &mut Window) {
    let mut target = GpuiWindowDrawTarget {
        window,
        origin_x: f32::from(bounds.left()),
        origin_y: f32::from(bounds.top()),
    };
    paint_pet_scene_to(
        params,
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
        &mut target,
    );
}

/// Master layered painter writing into any [`PetDrawTarget`] (GPUI Window or Web Canvas 2D).
pub fn paint_pet_scene_to(
    params: &PetRenderParams,
    width: f32,
    height: f32,
    target: &mut dyn PetDrawTarget,
) {
    if params.species == PetSpecies::None {
        return;
    }

    let side = width.min(height).max(1.0);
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

    let ctx = DrawCtx::new_sized(
        width,
        height,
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
            target,
            0.50,
            0.89,
            0.24 * rig.shadow_scale,
            0.048 * rig.shadow_scale,
            shadow_col,
        );
    }

    // 2. Back stage scene / stage aura
    fx::paint_back_stage_fx(&ctx, params, &rig, target);

    // 3. Back accessory layer (Cape)
    if let Some(acc) = params.accessory {
        accessories::paint_back_accessory(&ctx, acc, params, &rig, target);
    }

    // 4-8. Species skeletal puppet (tail -> body/limbs -> collar -> head/ears -> eyes/mouth)
    species::paint_species_puppet(&ctx, params, &rig, target);

    // 9. Front accessory layer (Scarf, Goggles, Crown, StarHat, Halo, CoffeeCup)
    if let Some(acc) = params.accessory {
        accessories::paint_front_accessory(&ctx, acc, params, &rig, target);
    }

    // 10. Foreground particles & weather umbrella/rain/snow
    fx::paint_front_fx_and_weather(&ctx, params, &rig, target);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct RecordingTarget {
        ovals: usize,
        filled_paths: usize,
        stroked_paths: usize,
        all_finite: bool,
    }

    impl RecordingTarget {
        fn new() -> Self {
            Self {
                all_finite: true,
                ..Self::default()
            }
        }

        fn check_pt(&mut self, p: (f32, f32)) {
            if !p.0.is_finite() || !p.1.is_finite() {
                self.all_finite = false;
            }
        }
    }

    impl PetDrawTarget for RecordingTarget {
        fn fill_oval(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, _fill: PetFill) {
            self.check_pt((cx, cy));
            self.check_pt((rx, ry));
            self.ovals += 1;
        }

        fn fill_path(
            &mut self,
            start: (f32, f32),
            segments: &[PetPathSegment],
            _closed: bool,
            _fill: PetFill,
        ) {
            self.check_pt(start);
            for seg in segments {
                match *seg {
                    PetPathSegment::LineTo(x, y) => self.check_pt((x, y)),
                    PetPathSegment::CubicTo { ctrl1, ctrl2, to } => {
                        self.check_pt(ctrl1);
                        self.check_pt(ctrl2);
                        self.check_pt(to);
                    }
                }
            }
            self.filled_paths += 1;
        }

        fn stroke_path(
            &mut self,
            start: (f32, f32),
            segments: &[PetPathSegment],
            _closed: bool,
            width: f32,
            _color: Hsla,
        ) {
            self.check_pt(start);
            if !width.is_finite() || width <= 0.0 {
                self.all_finite = false;
            }
            for seg in segments {
                match *seg {
                    PetPathSegment::LineTo(x, y) => self.check_pt((x, y)),
                    PetPathSegment::CubicTo { ctrl1, ctrl2, to } => {
                        self.check_pt(ctrl1);
                        self.check_pt(ctrl2);
                        self.check_pt(to);
                    }
                }
            }
            self.stroked_paths += 1;
        }
    }

    #[test]
    fn backend_agnostic_painter_emits_valid_geometry_for_all_species() {
        for species in [
            PetSpecies::Cat,
            PetSpecies::Dog,
            PetSpecies::Fox,
            PetSpecies::Shiba,
            PetSpecies::Dino,
        ] {
            let mut target = RecordingTarget::new();
            let params = PetRenderParams {
                species,
                accessory: Some(PetAccessory::Scarf),
                weather: PetWeather::Rainy,
                scene: PetScene::NightSleep,
                show_weather_fx: true,
                is_dark_theme: true,
                ..PetRenderParams::default()
            };
            paint_pet_scene_to(&params, 72.0, 72.0, &mut target);
            assert!(target.all_finite, "{species:?} emitted non-finite coords");
            assert!(
                target.ovals + target.filled_paths + target.stroked_paths > 10,
                "{species:?} emitted too few draw ops"
            );

            let mut toy_target = RecordingTarget::new();
            fx::paint_standalone_toy_to(species, 0.4, false, 22.0, 22.0, &mut toy_target);
            assert!(toy_target.all_finite);
            assert!(toy_target.filled_paths > 0);
        }
    }
}
