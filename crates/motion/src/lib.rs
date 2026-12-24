//! Shared motion helpers built directly on `gpui-kit`'s native frame-scheduled
//! motion layer (`gpui_kit::base::motion`) and semantic theme tokens
//! (`cx.theme().motion`).

pub use gpui_kit::base::motion::{MotionStatus, PresencePhase, TransitionId};
pub use gpui_kit::base::{ReduceMotionPreference, set_reduce_motion_preference};

use gpui_kit::base::motion::{
    MotionReveal, ReducedMotion, Transition, spring, transition_with_status,
};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyElement, App, ElementId, IntoElement as _, Pixels, Window, px, rems};

/// Normalized drawer rail progress above which labels and expanded controls mount.
pub const DRAWER_DETAILS_THRESHOLD: f32 = 0.12;

/// Maps normalized drawer expansion progress to label/control opacity so text
/// fades in after the rail begins clearing the icon lane.
pub fn reveal_opacity(progress: f32) -> f32 {
    ((progress.clamp(0.0, 1.0) - 0.15) / 0.65).clamp(0.0, 1.0)
}

/// Linearly interpolates between two pixel values by a clamped progress in `[0, 1]`.
pub fn lerp_pixels(from: Pixels, to: Pixels, progress: f32) -> Pixels {
    from + (to - from) * progress.clamp(0.0, 1.0)
}

/// Sampled state for a spring-driven auto-expanding rail/drawer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerRailSample {
    pub width: Pixels,
    pub progress: f32,
    pub label_opacity: f32,
    pub show_details: bool,
    pub floating: bool,
    pub resizable: bool,
}

/// Samples a critically damped spring transitioning between `rail_width` and
/// `expanded_width`. Setting `dragging = true` suspends spring lag so resize
/// handles track the pointer directly.
pub fn sample_drawer_rail(
    id: impl Into<TransitionId>,
    rail_width: Pixels,
    expanded_width: Pixels,
    expanded: bool,
    dragging: bool,
    window: &mut Window,
    cx: &mut App,
) -> DrawerRailSample {
    let policy = cx.theme().motion.spring_control.with_travel(!dragging);
    let target = if expanded || dragging {
        1.0_f32
    } else {
        0.0_f32
    };
    let progress = spring(id, target, policy, window, cx).clamp(0.0, 1.0);
    DrawerRailSample {
        width: lerp_pixels(rail_width, expanded_width, progress),
        progress,
        label_opacity: reveal_opacity(progress),
        show_details: progress > DRAWER_DETAILS_THRESHOLD,
        floating: progress > 0.01,
        resizable: progress > 0.9 || dragging,
    }
}

/// Origin edge for a floating panel slide transition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlideEdge {
    FromLeft,
    FromRight,
    FromTop,
    FromBottom,
    None,
}

/// Sampled presence state for a floating overlay (popover, palette, sheet).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatingPanelSample {
    pub phase: PresencePhase,
    pub progress: f32,
    pub opacity: f32,
    pub offset_x: Pixels,
    pub offset_y: Pixels,
}

impl FloatingPanelSample {
    pub const fn should_render(self) -> bool {
        !matches!(self.phase, PresencePhase::Absent)
    }

    pub const fn is_exiting(self) -> bool {
        matches!(self.phase, PresencePhase::Exiting)
    }

    pub const fn is_interactive(self) -> bool {
        matches!(self.phase, PresencePhase::Entering | PresencePhase::Present)
    }
}

/// Samples a spring-driven presence transition (fade + directional slide) for
/// floating panels. Uses a critically damped spring (`velocity = 0` start) so a
/// cold frame-0 layout spike never consumes most of the travel before frame 1.
/// Call this on every render while the host is mounted so exit transitions stay
/// alive until [`PresencePhase::Absent`].
pub fn sample_floating_panel(
    id: impl Into<TransitionId>,
    open: bool,
    edge: SlideEdge,
    window: &mut Window,
    cx: &mut App,
) -> FloatingPanelSample {
    let policy = cx.theme().motion.spring_control.with_epsilon(0.002);
    let target = if open { 1.0_f32 } else { 0.0_f32 };
    let raw = spring(id, target, policy, window, cx).clamp(0.0, 1.0);
    let (phase, progress) = if open {
        if (1.0 - raw) <= 0.005 {
            (PresencePhase::Present, 1.0)
        } else {
            (PresencePhase::Entering, raw)
        }
    } else if raw <= 0.005 {
        (PresencePhase::Absent, 0.0)
    } else {
        (PresencePhase::Exiting, raw)
    };
    let travel = rems(1.0).to_pixels(window.rem_size()) * (1.0 - progress);
    let (offset_x, offset_y) = match edge {
        SlideEdge::FromLeft => (-travel, px(0.0)),
        SlideEdge::FromRight => (travel, px(0.0)),
        SlideEdge::FromTop => (px(0.0), -travel),
        SlideEdge::FromBottom => (px(0.0), travel),
        SlideEdge::None => (px(0.0), px(0.0)),
    };
    let opacity = match phase {
        PresencePhase::Present => 1.0,
        PresencePhase::Absent => 0.0,
        PresencePhase::Entering => (progress * 1.35).clamp(0.0, 1.0),
        PresencePhase::Exiting => progress,
    };
    FloatingPanelSample {
        phase,
        progress,
        opacity,
        offset_x,
        offset_y,
    }
}

/// Samples a critically damped spring height (in pixels) for an accordion
/// pane. Pass `immediate = true` during pointer drag, window/container
/// resize, or initial unmeasured layout so heights track with zero lag.
pub fn sample_pane_height(
    id: impl Into<TransitionId>,
    target_height: f32,
    immediate: bool,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let policy = cx
        .theme()
        .motion
        .spring_control
        .with_epsilon(0.5)
        .with_travel(!immediate);
    let sampled = spring(id, target_height, policy, window, cx);
    if (sampled - target_height).abs() <= 0.5 {
        target_height
    } else {
        sampled.max(0.0)
    }
}

/// Sampled state for a lightweight collapsible disclosure section.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisclosureSample {
    pub progress: f32,
    pub status: MotionStatus,
}

impl DisclosureSample {
    pub const fn is_visible(self) -> bool {
        self.progress > 0.001
    }
}

/// Samples a normalized disclosure progress `[0, 1]` using theme fast timing.
pub fn sample_disclosure(
    id: impl Into<TransitionId>,
    expanded: bool,
    window: &mut Window,
    cx: &mut App,
) -> DisclosureSample {
    let motion = cx.theme().motion.clone();
    let policy = Transition::new(motion.duration_fast)
        .easing(if expanded {
            motion.easing_enter
        } else {
            motion.easing_exit
        })
        .reduced_motion(ReducedMotion::Finish);
    let value = transition_with_status(
        id,
        if expanded { 1.0_f32 } else { 0.0_f32 },
        policy,
        window,
        cx,
    );
    DisclosureSample {
        progress: value.value.clamp(0.0, 1.0),
        status: value.status,
    }
}

/// Wraps collapsible content in a measured, clipped vertical reveal driven by
/// normalized progress from [`sample_disclosure`].
pub fn disclosure_reveal(id: impl Into<ElementId>, progress: f32, child: AnyElement) -> AnyElement {
    MotionReveal::new(id, progress, child).into_any_element()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui_kit::{
        Context, IntoElement, ParentElement as _, Render, TestAppContext, VisualTestContext, div,
    };

    use super::*;

    #[test]
    fn reveal_opacity_and_lerp_pixels_clamp_and_interpolate() {
        assert_eq!(reveal_opacity(-0.2), 0.0);
        assert_eq!(reveal_opacity(0.0), 0.0);
        assert_eq!(reveal_opacity(0.15), 0.0);
        let mid = reveal_opacity(0.475);
        assert!((mid - 0.5).abs() < 0.001, "expected ~0.5, got {mid}");
        assert_eq!(reveal_opacity(0.8), 1.0);
        assert_eq!(reveal_opacity(1.5), 1.0);

        assert_eq!(lerp_pixels(px(48.0), px(216.0), -1.0), px(48.0));
        assert_eq!(lerp_pixels(px(48.0), px(216.0), 0.0), px(48.0));
        assert_eq!(lerp_pixels(px(48.0), px(216.0), 0.5), px(132.0));
        assert_eq!(lerp_pixels(px(48.0), px(216.0), 2.0), px(216.0));
    }

    struct MotionProbe {
        drawer_expanded: Rc<Cell<bool>>,
        drawer_dragging: Rc<Cell<bool>>,
        drawer_sample: Rc<Cell<Option<DrawerRailSample>>>,
        panel_open: Rc<Cell<bool>>,
        panel_edge: SlideEdge,
        panel_sample: Rc<Cell<Option<FloatingPanelSample>>>,
        disclosure_open: Rc<Cell<bool>>,
        disclosure_sample: Rc<Cell<Option<DisclosureSample>>>,
        pane_target_h: Rc<Cell<f32>>,
        pane_immediate: Rc<Cell<bool>>,
        pane_sample_h: Rc<Cell<Option<f32>>>,
    }

    impl Render for MotionProbe {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let drawer = sample_drawer_rail(
                "probe-drawer",
                px(48.0),
                px(216.0),
                self.drawer_expanded.get(),
                self.drawer_dragging.get(),
                window,
                cx,
            );
            self.drawer_sample.set(Some(drawer));

            let panel = sample_floating_panel(
                "probe-panel",
                self.panel_open.get(),
                self.panel_edge,
                window,
                cx,
            );
            self.panel_sample.set(Some(panel));

            let disclosure =
                sample_disclosure("probe-disclosure", self.disclosure_open.get(), window, cx);
            self.disclosure_sample.set(Some(disclosure));

            let pane_h = sample_pane_height(
                "probe-pane-height",
                self.pane_target_h.get(),
                self.pane_immediate.get(),
                window,
                cx,
            );
            self.pane_sample_h.set(Some(pane_h));

            div().child("probe")
        }
    }

    struct ProbeHandles {
        drawer_expanded: Rc<Cell<bool>>,
        drawer_dragging: Rc<Cell<bool>>,
        drawer_sample: Rc<Cell<Option<DrawerRailSample>>>,
        panel_open: Rc<Cell<bool>>,
        panel_sample: Rc<Cell<Option<FloatingPanelSample>>>,
        disclosure_open: Rc<Cell<bool>>,
        disclosure_sample: Rc<Cell<Option<DisclosureSample>>>,
        pane_target_h: Rc<Cell<f32>>,
        pane_immediate: Rc<Cell<bool>>,
        pane_sample_h: Rc<Cell<Option<f32>>>,
        cx: VisualTestContext,
    }

    fn mount_probe(cx: &mut TestAppContext, panel_edge: SlideEdge) -> ProbeHandles {
        cx.update(gpui_kit::init);
        let drawer_expanded = Rc::new(Cell::new(false));
        let drawer_dragging = Rc::new(Cell::new(false));
        let drawer_sample = Rc::new(Cell::new(None));
        let panel_open = Rc::new(Cell::new(false));
        let panel_sample = Rc::new(Cell::new(None));
        let disclosure_open = Rc::new(Cell::new(false));
        let disclosure_sample = Rc::new(Cell::new(None));
        let pane_target_h = Rc::new(Cell::new(36.0));
        let pane_immediate = Rc::new(Cell::new(false));
        let pane_sample_h = Rc::new(Cell::new(None));

        let d_exp = Rc::clone(&drawer_expanded);
        let d_drag = Rc::clone(&drawer_dragging);
        let d_out = Rc::clone(&drawer_sample);
        let p_open = Rc::clone(&panel_open);
        let p_out = Rc::clone(&panel_sample);
        let disc_open = Rc::clone(&disclosure_open);
        let disc_out = Rc::clone(&disclosure_sample);
        let pane_t = Rc::clone(&pane_target_h);
        let pane_imm = Rc::clone(&pane_immediate);
        let pane_out = Rc::clone(&pane_sample_h);

        let window = cx.add_window(move |_, _| MotionProbe {
            drawer_expanded: d_exp,
            drawer_dragging: d_drag,
            drawer_sample: d_out,
            panel_open: p_open,
            panel_edge,
            panel_sample: p_out,
            disclosure_open: disc_open,
            disclosure_sample: disc_out,
            pane_target_h: pane_t,
            pane_immediate: pane_imm,
            pane_sample_h: pane_out,
        });
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.update(|window, cx| window.draw(cx).clear(cx));
        ProbeHandles {
            drawer_expanded,
            drawer_dragging,
            drawer_sample,
            panel_open,
            panel_sample,
            disclosure_open,
            disclosure_sample,
            pane_target_h,
            pane_immediate,
            pane_sample_h,
            cx: visual,
        }
    }

    fn draw_after(cx: &mut VisualTestContext, ms: u64) {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    #[gpui_kit::test]
    fn drawer_rail_interpolates_reverses_snaps_when_dragging_and_respects_reduced_motion(
        cx: &mut TestAppContext,
    ) {
        let mut p = mount_probe(cx, SlideEdge::FromLeft);

        let initial = p.drawer_sample.get().unwrap();
        assert_eq!(initial.width, px(48.0));
        assert!(!initial.floating);

        p.drawer_expanded.set(true);
        draw_after(&mut p.cx, 1);
        draw_after(&mut p.cx, 48);
        let mid = p.drawer_sample.get().unwrap();
        assert!(
            mid.progress > 0.0 && mid.progress < 1.0,
            "expected mid spring progress, got {}",
            mid.progress
        );
        assert!(mid.width > px(48.0) && mid.width < px(216.0));
        assert!(mid.floating);

        // Reverse mid-flight: first frame latches target=false, then spring decelerates and turns around.
        p.drawer_expanded.set(false);
        draw_after(&mut p.cx, 1);
        let turn_peak = p.drawer_sample.get().unwrap();
        draw_after(&mut p.cx, 160);
        let reversed = p.drawer_sample.get().unwrap();
        assert!(
            reversed.progress < turn_peak.progress,
            "expected spring to reverse below peak {}: got {}",
            turn_peak.progress,
            reversed.progress
        );

        // Dragging suspends spring lag immediately.
        p.drawer_dragging.set(true);
        draw_after(&mut p.cx, 1);
        let dragged = p.drawer_sample.get().unwrap();
        assert_eq!(dragged.progress, 1.0);
        assert_eq!(dragged.width, px(216.0));
        assert!(dragged.resizable);

        // Reduced motion settles immediately on release.
        p.drawer_dragging.set(false);
        p.cx.update(|_, cx| set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx));
        draw_after(&mut p.cx, 1);
        let reduced = p.drawer_sample.get().unwrap();
        assert_eq!(reduced.progress, 0.0);
        assert_eq!(reduced.width, px(48.0));
    }

    #[gpui_kit::test]
    fn floating_panel_cycles_presence_phases_and_slide_directions(cx: &mut TestAppContext) {
        let mut p = mount_probe(cx, SlideEdge::FromLeft);

        let rest = p.panel_sample.get().unwrap();
        assert_eq!(rest.phase, PresencePhase::Absent);
        assert!(!rest.should_render());
        assert!(rest.offset_x < px(0.0));

        p.panel_open.set(true);
        draw_after(&mut p.cx, 1);
        draw_after(&mut p.cx, 40);
        let entering = p.panel_sample.get().unwrap();
        assert_eq!(entering.phase, PresencePhase::Entering);
        assert!(entering.should_render() && entering.is_interactive());
        assert!(entering.opacity > 0.0 && entering.opacity <= 1.0);
        assert!(entering.offset_x < px(0.0));
        // Spring starts from zero velocity so a 40ms step stays smooth instead of jumping >75%.
        assert!(
            entering.progress < 0.75,
            "expected smooth spring enter at 40ms, got {}",
            entering.progress
        );

        // Reverse mid-flight: spring decelerates and reverses cleanly instead of snapping.
        p.panel_open.set(false);
        draw_after(&mut p.cx, 1);
        let turn_peak = p.panel_sample.get().unwrap();
        assert_eq!(turn_peak.phase, PresencePhase::Exiting);
        draw_after(&mut p.cx, 180);
        let reversing = p.panel_sample.get().unwrap();
        assert!(
            reversing.progress < turn_peak.progress,
            "expected reversing progress below peak {}: got {}",
            turn_peak.progress,
            reversing.progress
        );
        draw_after(&mut p.cx, 450);
        assert_eq!(p.panel_sample.get().unwrap().phase, PresencePhase::Absent);

        // Full enter -> present -> exit -> absent cycle.
        p.panel_open.set(true);
        draw_after(&mut p.cx, 1);
        draw_after(&mut p.cx, 450);
        let present = p.panel_sample.get().unwrap();
        assert_eq!(present.phase, PresencePhase::Present);
        assert_eq!(present.opacity, 1.0);
        assert_eq!(present.offset_x, px(0.0));

        p.panel_open.set(false);
        draw_after(&mut p.cx, 1);
        draw_after(&mut p.cx, 40);
        let exiting = p.panel_sample.get().unwrap();
        assert_eq!(exiting.phase, PresencePhase::Exiting);
        assert!(exiting.should_render() && exiting.is_exiting());
        assert!(exiting.opacity > 0.0 && exiting.opacity < 1.0);

        draw_after(&mut p.cx, 450);
        let absent = p.panel_sample.get().unwrap();
        assert_eq!(absent.phase, PresencePhase::Absent);
        assert!(!absent.should_render());

        // Reduced motion skips enter/exit phases immediately.
        p.cx.update(|_, cx| set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx));
        p.panel_open.set(true);
        draw_after(&mut p.cx, 1);
        assert_eq!(p.panel_sample.get().unwrap().phase, PresencePhase::Present);
        p.panel_open.set(false);
        draw_after(&mut p.cx, 1);
        assert_eq!(p.panel_sample.get().unwrap().phase, PresencePhase::Absent);
    }

    #[gpui_kit::test]
    fn pane_height_interpolates_snaps_when_immediate_and_respects_reduced_motion(
        cx: &mut TestAppContext,
    ) {
        let mut p = mount_probe(cx, SlideEdge::FromLeft);
        assert_eq!(p.pane_sample_h.get().unwrap(), 36.0);

        p.pane_target_h.set(220.0);
        draw_after(&mut p.cx, 1);
        draw_after(&mut p.cx, 48);
        let mid = p.pane_sample_h.get().unwrap();
        assert!(mid > 36.0 && mid < 220.0, "expected mid height, got {mid}");

        draw_after(&mut p.cx, 450);
        assert_eq!(p.pane_sample_h.get().unwrap(), 220.0);

        p.pane_immediate.set(true);
        p.pane_target_h.set(96.0);
        draw_after(&mut p.cx, 1);
        assert_eq!(p.pane_sample_h.get().unwrap(), 96.0);

        p.pane_immediate.set(false);
        p.cx.update(|_, cx| set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx));
        p.pane_target_h.set(180.0);
        draw_after(&mut p.cx, 1);
        assert_eq!(p.pane_sample_h.get().unwrap(), 180.0);
    }

    #[gpui_kit::test]
    fn disclosure_interpolates_open_and_close(cx: &mut TestAppContext) {
        let mut p = mount_probe(cx, SlideEdge::FromRight);

        assert_eq!(p.disclosure_sample.get().unwrap().progress, 0.0);
        assert!(!p.disclosure_sample.get().unwrap().is_visible());

        p.disclosure_open.set(true);
        draw_after(&mut p.cx, 1);
        draw_after(&mut p.cx, 40);
        let opening = p.disclosure_sample.get().unwrap();
        assert!(opening.progress > 0.0 && opening.progress < 1.0);
        assert!(opening.is_visible());

        draw_after(&mut p.cx, 200);
        assert_eq!(p.disclosure_sample.get().unwrap().progress, 1.0);

        p.disclosure_open.set(false);
        draw_after(&mut p.cx, 1);
        draw_after(&mut p.cx, 200);
        assert_eq!(p.disclosure_sample.get().unwrap().progress, 0.0);
        assert!(!p.disclosure_sample.get().unwrap().is_visible());
    }
}
