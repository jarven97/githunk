//! Independent lightweight Canvas 2D + CSS `translate3d` host for FreeRoam
//! desktop pets on the Web platform.
//!
//! Keeping FreeRoam pet animations on a dedicated small `<canvas>` bypasses
//! full-window GPUI WebGPU scene replays on every pet animation tick, while
//! reusing 100% of `crates/pet` rigging, physics, and vector geometry via
//! [`githunk_pet::PetDrawTarget`].

use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    Anchor, Context, DismissEvent, Entity, Focusable, Hsla, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, Render, Rgba, Styled, Subscription, Window, anchored, deferred,
    div, px,
};

#[cfg(target_family = "wasm")]
use std::cell::{Cell, RefCell};
#[cfg(target_family = "wasm")]
use std::rc::Rc;

#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub(crate) fn hsla_to_css(color: Hsla) -> String {
    let rgba: Rgba = color.into();
    let r = (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("rgba({r},{g},{b},{:.4})", rgba.a.clamp(0.0, 1.0))
}

/// Computes Canvas 2D `createLinearGradient(x0, y0, x1, y1)` endpoints matching
/// CSS / GPUI `linear_gradient(angle_deg, ...)` orientation over a bounding box.
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub(crate) fn canvas_gradient_endpoints(
    angle_deg: f32,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
) -> (f64, f64, f64, f64) {
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let hw = ((max_x - min_x) * 0.5).max(0.5);
    let hh = ((max_y - min_y) * 0.5).max(0.5);
    let rad = angle_deg.to_radians();
    let dx = rad.sin();
    let dy = -rad.cos();
    let half_len = (hw * dx.abs() + hh * dy.abs()).max(0.5);
    (
        f64::from(cx - dx * half_len),
        f64::from(cy - dy * half_len),
        f64::from(cx + dx * half_len),
        f64::from(cy + dy * half_len),
    )
}

/// Computes `(dom_layer_visible, handoff_to_overlay)` for the Web pet host.
///
/// While a context menu or modal is open over a visible FreeRoam pet, the DOM
/// `<canvas>` (`z-index: 5`) hides so it never covers GPUI popups, and hands
/// rendering off to the in-window `PetRoamOverlayView` (priority 2 <
/// `POPUP_PRIORITY`) so the pet stays visible behind the menu/modal.
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub(crate) fn web_pet_layer_visibility(
    window_visible: bool,
    species_visible: bool,
    is_free_roam: bool,
    modal_open: bool,
    menu_open: bool,
) -> (bool, bool) {
    let pet_active_in_roam = window_visible && species_visible && is_free_roam;
    let dom_layer_visible = pet_active_in_roam && !modal_open && !menu_open;
    let handoff_to_overlay = pet_active_in_roam && !dom_layer_visible;
    (dom_layer_visible, handoff_to_overlay)
}

/// Main-window GPUI overlay hosting the right-click `PopupMenu` when the user
/// right-clicks the independent DOM Canvas 2D pet.
pub(crate) struct WebPetContextMenuHost {
    controller: Entity<githunk_pet::PetController>,
    active_menu: Option<(Point<Pixels>, Anchor, Entity<PopupMenu>)>,
    _dismiss_sub: Option<Subscription>,
}

impl WebPetContextMenuHost {
    pub(crate) fn new(controller: Entity<githunk_pet::PetController>) -> Self {
        Self {
            controller,
            active_menu: None,
            _dismiss_sub: None,
        }
    }

    #[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
    pub(crate) fn is_open(&self) -> bool {
        self.active_menu.is_some()
    }

    #[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
    pub(crate) fn open_at(
        &mut self,
        position: Point<Pixels>,
        anchor: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let controller_weak = self.controller.downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            githunk_pet::build_pet_context_menu(menu, controller_weak.clone(), window, cx)
        });
        if menu.read(cx).is_empty() {
            return;
        }
        menu.focus_handle(cx).focus(window, cx);
        let sub = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.active_menu = None;
            this._dismiss_sub = None;
            cx.notify();
        });
        self.active_menu = Some((position, anchor, menu));
        self._dismiss_sub = Some(sub);
        cx.notify();
    }
}

impl Render for WebPetContextMenuHost {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Some((position, anchor, menu)) = self.active_menu.clone() else {
            return div().hidden().into_any_element();
        };
        deferred(
            anchored().child(
                div()
                    .w(window.bounds().size.width)
                    .h(window.bounds().size.height)
                    .on_scroll(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        anchored()
                            .position(position)
                            .snap_to_window_with_margin(px(8.))
                            .anchor(anchor)
                            .child(menu),
                    ),
            ),
        )
        .with_priority(POPUP_PRIORITY)
        .into_any_element()
    }
}

#[cfg(target_family = "wasm")]
mod wasm_host {
    use super::*;
    use std::f64::consts::TAU;

    use futures::channel::mpsc;
    use githunk_pet::{
        BubbleHorizontalAlign, PetController, PetDrawTarget, PetFill, PetHabitatMode,
        PetPathSegment, PetRoamOverlayView, PetRuntimeState, ROAM_PET_BASE_H_PX,
        ROAM_PET_BASE_W_PX, bubble_horizontal_align, capture_roam_frame, detect_touch_zone,
        paint_pet_scene_to, paint_standalone_toy_to,
    };
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::{App, point};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    pub(crate) enum WebPetDomCommand {
        PointerDown { x: f32, y: f32, click_count: usize },
        PointerMove { x: f32, y: f32 },
        PointerUp { x: f32, y: f32 },
        HoverChanged,
        Wheel(f32),
        ContextMenu { x: f32, y: f32 },
        RallyToy,
        ActivateBubble,
        VisibilityChanged(bool),
        WindowFocusChanged(bool),
        ViewportResized,
    }

    struct Canvas2dDrawTarget<'a> {
        ctx: &'a web_sys::CanvasRenderingContext2d,
    }

    impl<'a> Canvas2dDrawTarget<'a> {
        fn apply_fill(&self, min_x: f32, min_y: f32, max_x: f32, max_y: f32, fill: PetFill) {
            match fill {
                PetFill::Solid(color) => {
                    self.ctx.set_fill_style_str(&hsla_to_css(color));
                }
                PetFill::LinearGradient {
                    angle_deg,
                    top,
                    bottom,
                } => {
                    let (x0, y0, x1, y1) =
                        canvas_gradient_endpoints(angle_deg, min_x, min_y, max_x, max_y);
                    let grad = self.ctx.create_linear_gradient(x0, y0, x1, y1);
                    let _ = grad.add_color_stop(0.0, &hsla_to_css(top));
                    let _ = grad.add_color_stop(1.0, &hsla_to_css(bottom));
                    self.ctx.set_fill_style_canvas_gradient(&grad);
                }
            }
        }

        fn trace_path(&self, start: (f32, f32), segments: &[PetPathSegment], closed: bool) {
            self.ctx.begin_path();
            self.ctx.move_to(f64::from(start.0), f64::from(start.1));
            for &seg in segments {
                match seg {
                    PetPathSegment::LineTo(x, y) => {
                        self.ctx.line_to(f64::from(x), f64::from(y));
                    }
                    PetPathSegment::CubicTo { ctrl1, ctrl2, to } => {
                        self.ctx.bezier_curve_to(
                            f64::from(ctrl1.0),
                            f64::from(ctrl1.1),
                            f64::from(ctrl2.0),
                            f64::from(ctrl2.1),
                            f64::from(to.0),
                            f64::from(to.1),
                        );
                    }
                }
            }
            if closed {
                self.ctx.close_path();
            }
        }
    }

    impl PetDrawTarget for Canvas2dDrawTarget<'_> {
        fn fill_oval(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, fill: PetFill) {
            self.ctx.begin_path();
            if self
                .ctx
                .ellipse(
                    f64::from(cx),
                    f64::from(cy),
                    f64::from(rx.max(0.1)),
                    f64::from(ry.max(0.1)),
                    0.0,
                    0.0,
                    TAU,
                )
                .is_ok()
            {
                self.apply_fill(cx - rx, cy - ry, cx + rx, cy + ry, fill);
                self.ctx.fill();
            }
        }

        fn fill_path(
            &mut self,
            start: (f32, f32),
            segments: &[PetPathSegment],
            closed: bool,
            fill: PetFill,
        ) {
            let mut min_x = start.0;
            let mut max_x = start.0;
            let mut min_y = start.1;
            let mut max_y = start.1;
            for &seg in segments {
                match seg {
                    PetPathSegment::LineTo(x, y) => {
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                    PetPathSegment::CubicTo { ctrl1, ctrl2, to } => {
                        for (x, y) in [ctrl1, ctrl2, to] {
                            min_x = min_x.min(x);
                            max_x = max_x.max(x);
                            min_y = min_y.min(y);
                            max_y = max_y.max(y);
                        }
                    }
                }
            }
            self.trace_path(start, segments, closed);
            self.apply_fill(min_x, min_y, max_x, max_y, fill);
            self.ctx.fill();
        }

        fn stroke_path(
            &mut self,
            start: (f32, f32),
            segments: &[PetPathSegment],
            closed: bool,
            width: f32,
            color: Hsla,
        ) {
            self.trace_path(start, segments, closed);
            self.ctx.set_line_cap("round");
            self.ctx.set_line_join("round");
            self.ctx.set_miter_limit(4.0);
            self.ctx.set_line_width(f64::from(width.max(0.1)));
            self.ctx.set_stroke_style_str(&hsla_to_css(color));
            self.ctx.stroke();
        }
    }

    struct DomListenerGuard {
        target: web_sys::EventTarget,
        event_type: &'static str,
        closure: Closure<dyn FnMut(web_sys::Event)>,
    }

    impl DomListenerGuard {
        fn attach(
            target: web_sys::EventTarget,
            event_type: &'static str,
            callback: impl FnMut(web_sys::Event) + 'static,
        ) -> Self {
            let closure = Closure::wrap(Box::new(callback) as Box<dyn FnMut(web_sys::Event)>);
            let _ = target
                .add_event_listener_with_callback(event_type, closure.as_ref().unchecked_ref());
            Self {
                target,
                event_type,
                closure,
            }
        }
    }

    impl Drop for DomListenerGuard {
        fn drop(&mut self) {
            let _ = self.target.remove_event_listener_with_callback(
                self.event_type,
                self.closure.as_ref().unchecked_ref(),
            );
        }
    }

    struct CanvasSyncCache {
        layer_visible: bool,
        pet_backing_size: (u32, u32),
        pet_logical_size: (u32, u32),
        pet_pos_px: (i32, i32),
        dragging: bool,
        toy_visible: bool,
        toy_backing_size: (u32, u32),
        toy_pos_px: (i32, i32),
        bubble_text: Option<String>,
        bubble_actionable: bool,
        bubble_pos: Option<(i32, i32, BubbleHorizontalAlign)>,
        tooltip_text: Option<String>,
        tooltip_pos: Option<(i32, i32)>,
        popup_css_key: Option<(String, String, String)>,
    }

    impl Default for CanvasSyncCache {
        fn default() -> Self {
            Self {
                layer_visible: false,
                pet_backing_size: (0, 0),
                pet_logical_size: (0, 0),
                pet_pos_px: (i32::MIN, i32::MIN),
                dragging: false,
                toy_visible: false,
                toy_backing_size: (0, 0),
                toy_pos_px: (i32::MIN, i32::MIN),
                bubble_text: None,
                bubble_actionable: false,
                bubble_pos: None,
                tooltip_text: None,
                tooltip_pos: None,
                popup_css_key: None,
            }
        }
    }

    /// Owns the fixed DOM overlay container, small pet & toy `<canvas>` elements,
    /// speech bubble / hover tooltip divs, and browser event listeners.
    pub(crate) struct WebPetCanvasHost {
        layer: web_sys::HtmlDivElement,
        pet_canvas: web_sys::HtmlCanvasElement,
        pet_ctx: web_sys::CanvasRenderingContext2d,
        toy_canvas: web_sys::HtmlCanvasElement,
        toy_ctx: web_sys::CanvasRenderingContext2d,
        bubble_el: web_sys::HtmlDivElement,
        tooltip_el: web_sys::HtmlDivElement,
        hovered: Rc<Cell<bool>>,
        cache: RefCell<CanvasSyncCache>,
        _listeners: Vec<DomListenerGuard>,
    }

    impl WebPetCanvasHost {
        pub(crate) fn mount(cmd_tx: mpsc::UnboundedSender<WebPetDomCommand>) -> Option<Self> {
            let window = web_sys::window()?;
            let document = window.document()?;
            let body = document.body()?;

            // Remove any stale container from an earlier instance if present.
            if let Some(existing) = document.get_element_by_id("githunk-web-pet-layer") {
                existing.remove();
            }

            let layer: web_sys::HtmlDivElement =
                document.create_element("div").ok()?.dyn_into().ok()?;
            layer.set_id("githunk-web-pet-layer");
            let layer_style = layer.style();
            let _ = layer_style.set_property("position", "fixed");
            let _ = layer_style.set_property("inset", "0");
            let _ = layer_style.set_property("pointer-events", "none");
            let _ = layer_style.set_property("z-index", "5");
            let _ = layer_style.set_property("display", "none");
            let _ = layer_style.set_property("user-select", "none");

            let pet_canvas: web_sys::HtmlCanvasElement =
                document.create_element("canvas").ok()?.dyn_into().ok()?;
            let pet_style = pet_canvas.style();
            let _ = pet_style.set_property("position", "fixed");
            let _ = pet_style.set_property("left", "0");
            let _ = pet_style.set_property("top", "0");
            let _ = pet_style.set_property("pointer-events", "auto");
            let _ = pet_style.set_property("touch-action", "none");
            let _ = pet_style.set_property("will-change", "transform");
            let _ = pet_style.set_property("cursor", "grab");
            let pet_ctx: web_sys::CanvasRenderingContext2d =
                pet_canvas.get_context("2d").ok()??.dyn_into().ok()?;

            let toy_canvas: web_sys::HtmlCanvasElement =
                document.create_element("canvas").ok()?.dyn_into().ok()?;
            let toy_style = toy_canvas.style();
            let _ = toy_style.set_property("position", "fixed");
            let _ = toy_style.set_property("left", "0");
            let _ = toy_style.set_property("top", "0");
            let _ = toy_style.set_property("pointer-events", "auto");
            let _ = toy_style.set_property("touch-action", "none");
            let _ = toy_style.set_property("will-change", "transform");
            let _ = toy_style.set_property("cursor", "pointer");
            let _ = toy_style.set_property("display", "none");
            let toy_ctx: web_sys::CanvasRenderingContext2d =
                toy_canvas.get_context("2d").ok()??.dyn_into().ok()?;

            let bubble_el: web_sys::HtmlDivElement =
                document.create_element("div").ok()?.dyn_into().ok()?;
            let bubble_style = bubble_el.style();
            let _ = bubble_style.set_property("position", "fixed");
            let _ = bubble_style.set_property("left", "0");
            let _ = bubble_style.set_property("top", "0");
            let _ = bubble_style.set_property("padding", "3px 8px");
            let _ = bubble_style.set_property("border-radius", "6px");
            let _ = bubble_style.set_property("border", "1px solid transparent");
            let _ = bubble_style.set_property("font-size", "12px");
            let _ = bubble_style.set_property("line-height", "16px");
            let _ = bubble_style.set_property(
                "font-family",
                "ui-sans-serif, system-ui, -apple-system, sans-serif",
            );
            let _ = bubble_style.set_property("white-space", "nowrap");
            let _ = bubble_style.set_property("box-shadow", "0 2px 6px rgba(0, 0, 0, 0.16)");
            let _ = bubble_style.set_property("pointer-events", "none");
            let _ = bubble_style.set_property("display", "none");

            let tooltip_el: web_sys::HtmlDivElement =
                document.create_element("div").ok()?.dyn_into().ok()?;
            let tooltip_style = tooltip_el.style();
            let _ = tooltip_style.set_property("position", "fixed");
            let _ = tooltip_style.set_property("left", "0");
            let _ = tooltip_style.set_property("top", "0");
            let _ = tooltip_style.set_property("padding", "3px 8px");
            let _ = tooltip_style.set_property("border-radius", "6px");
            let _ = tooltip_style.set_property("border", "1px solid transparent");
            let _ = tooltip_style.set_property("font-size", "11px");
            let _ = tooltip_style.set_property("line-height", "15px");
            let _ = tooltip_style.set_property(
                "font-family",
                "ui-sans-serif, system-ui, -apple-system, sans-serif",
            );
            let _ = tooltip_style.set_property("white-space", "nowrap");
            let _ = tooltip_style.set_property("box-shadow", "0 2px 8px rgba(0, 0, 0, 0.2)");
            let _ = tooltip_style.set_property("pointer-events", "none");
            let _ = tooltip_style.set_property("display", "none");

            let _ = layer.append_child(toy_canvas.as_ref());
            let _ = layer.append_child(pet_canvas.as_ref());
            let _ = layer.append_child(bubble_el.as_ref());
            let _ = layer.append_child(tooltip_el.as_ref());
            let _ = body.append_child(layer.as_ref());

            let hovered = Rc::new(Cell::new(false));
            let active_pointer_id: Rc<Cell<Option<i32>>> = Rc::new(Cell::new(None));
            let mut listeners = Vec::with_capacity(12);

            // Pet pointer events
            let pet_target: web_sys::EventTarget = pet_canvas.clone().into();
            {
                let tx = cmd_tx.clone();
                let canvas_el = pet_canvas.clone();
                let capture_id = Rc::clone(&active_pointer_id);
                listeners.push(DomListenerGuard::attach(
                    pet_target.clone(),
                    "pointerdown",
                    move |event| {
                        let Ok(pe) = event.dyn_into::<web_sys::PointerEvent>() else {
                            return;
                        };
                        if pe.button() != 0 {
                            return;
                        }
                        pe.stop_propagation();
                        let pid = pe.pointer_id();
                        if canvas_el.set_pointer_capture(pid).is_ok() {
                            capture_id.set(Some(pid));
                        }
                        let _ = tx.unbounded_send(WebPetDomCommand::PointerDown {
                            x: pe.client_x() as f32,
                            y: pe.client_y() as f32,
                            click_count: pe.detail().max(1) as usize,
                        });
                    },
                ));
            }
            {
                let tx = cmd_tx.clone();
                listeners.push(DomListenerGuard::attach(
                    pet_target.clone(),
                    "pointermove",
                    move |event| {
                        let Ok(pe) = event.dyn_into::<web_sys::PointerEvent>() else {
                            return;
                        };
                        let _ = tx.unbounded_send(WebPetDomCommand::PointerMove {
                            x: pe.client_x() as f32,
                            y: pe.client_y() as f32,
                        });
                    },
                ));
            }
            for ev_name in ["pointerup", "pointercancel"] {
                let tx = cmd_tx.clone();
                let canvas_el = pet_canvas.clone();
                let capture_id = Rc::clone(&active_pointer_id);
                listeners.push(DomListenerGuard::attach(
                    pet_target.clone(),
                    ev_name,
                    move |event| {
                        let Ok(pe) = event.dyn_into::<web_sys::PointerEvent>() else {
                            return;
                        };
                        if let Some(pid) = capture_id.take() {
                            let _ = canvas_el.release_pointer_capture(pid);
                        }
                        let _ = tx.unbounded_send(WebPetDomCommand::PointerUp {
                            x: pe.client_x() as f32,
                            y: pe.client_y() as f32,
                        });
                    },
                ));
            }
            {
                let tx = cmd_tx.clone();
                let hovered_in = Rc::clone(&hovered);
                listeners.push(DomListenerGuard::attach(
                    pet_target.clone(),
                    "pointerenter",
                    move |_| {
                        hovered_in.set(true);
                        let _ = tx.unbounded_send(WebPetDomCommand::HoverChanged);
                    },
                ));
            }
            {
                let tx = cmd_tx.clone();
                let hovered_out = Rc::clone(&hovered);
                listeners.push(DomListenerGuard::attach(
                    pet_target.clone(),
                    "pointerleave",
                    move |_| {
                        hovered_out.set(false);
                        let _ = tx.unbounded_send(WebPetDomCommand::HoverChanged);
                    },
                ));
            }
            {
                let tx = cmd_tx.clone();
                listeners.push(DomListenerGuard::attach(
                    pet_target.clone(),
                    "wheel",
                    move |event| {
                        let Ok(we) = event.dyn_into::<web_sys::WheelEvent>() else {
                            return;
                        };
                        we.prevent_default();
                        we.stop_propagation();
                        let raw = we.delta_y() as f32;
                        let delta_lines = match we.delta_mode() {
                            web_sys::WheelEvent::DOM_DELTA_LINE => raw,
                            web_sys::WheelEvent::DOM_DELTA_PAGE => raw * 12.0,
                            _ => raw / 24.0,
                        };
                        let _ = tx.unbounded_send(WebPetDomCommand::Wheel(delta_lines));
                    },
                ));
            }
            {
                let tx = cmd_tx.clone();
                listeners.push(DomListenerGuard::attach(
                    pet_target,
                    "contextmenu",
                    move |event| {
                        let Ok(me) = event.dyn_into::<web_sys::MouseEvent>() else {
                            return;
                        };
                        me.prevent_default();
                        me.stop_propagation();
                        let _ = tx.unbounded_send(WebPetDomCommand::ContextMenu {
                            x: me.client_x() as f32,
                            y: me.client_y() as f32,
                        });
                    },
                ));
            }

            // Thrown toy click
            {
                let tx = cmd_tx.clone();
                let toy_target: web_sys::EventTarget = toy_canvas.clone().into();
                listeners.push(DomListenerGuard::attach(
                    toy_target,
                    "pointerdown",
                    move |event| {
                        let Ok(pe) = event.dyn_into::<web_sys::PointerEvent>() else {
                            return;
                        };
                        if pe.button() == 0 {
                            pe.stop_propagation();
                            let _ = tx.unbounded_send(WebPetDomCommand::RallyToy);
                        }
                    },
                ));
            }

            // Actionable speech bubble click
            {
                let tx = cmd_tx.clone();
                let bubble_target: web_sys::EventTarget = bubble_el.clone().into();
                listeners.push(DomListenerGuard::attach(
                    bubble_target,
                    "pointerdown",
                    move |event| {
                        let Ok(pe) = event.dyn_into::<web_sys::PointerEvent>() else {
                            return;
                        };
                        if pe.button() == 0 {
                            pe.stop_propagation();
                            let _ = tx.unbounded_send(WebPetDomCommand::ActivateBubble);
                        }
                    },
                ));
            }

            // Browser tab visibility & focus gating -> 0% CPU when hidden
            {
                let tx = cmd_tx.clone();
                let doc_for_cb = document.clone();
                let doc_target: web_sys::EventTarget = document.into();
                listeners.push(DomListenerGuard::attach(
                    doc_target,
                    "visibilitychange",
                    move |_| {
                        let visible = !doc_for_cb.hidden();
                        let _ = tx.unbounded_send(WebPetDomCommand::VisibilityChanged(visible));
                    },
                ));
            }
            {
                let win_target: web_sys::EventTarget = window.clone().into();
                let tx_focus = cmd_tx.clone();
                listeners.push(DomListenerGuard::attach(
                    win_target.clone(),
                    "focus",
                    move |_| {
                        let _ = tx_focus.unbounded_send(WebPetDomCommand::WindowFocusChanged(true));
                    },
                ));
                let tx_blur = cmd_tx.clone();
                listeners.push(DomListenerGuard::attach(
                    win_target.clone(),
                    "blur",
                    move |_| {
                        let _ = tx_blur.unbounded_send(WebPetDomCommand::WindowFocusChanged(false));
                    },
                ));
                listeners.push(DomListenerGuard::attach(win_target, "resize", move |_| {
                    let _ = cmd_tx.unbounded_send(WebPetDomCommand::ViewportResized);
                }));
            }

            Some(Self {
                layer,
                pet_canvas,
                pet_ctx,
                toy_canvas,
                toy_ctx,
                bubble_el,
                tooltip_el,
                hovered,
                cache: RefCell::new(CanvasSyncCache::default()),
                _listeners: listeners,
            })
        }

        pub(crate) fn viewport_size_px() -> (f32, f32) {
            let Some(window) = web_sys::window() else {
                return (1280.0, 800.0);
            };
            let w = window
                .inner_width()
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(1280.0) as f32;
            let h = window
                .inner_height()
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(800.0) as f32;
            (w.max(1.0), h.max(1.0))
        }

        pub(crate) fn sync(
            &self,
            pet_controller: &Entity<PetController>,
            pet_overlay: &Entity<PetRoamOverlayView>,
            context_menu_host: &Entity<WebPetContextMenuHost>,
            cx: &mut App,
        ) {
            let (layer_visible, handoff_to_overlay) = {
                let ctrl = pet_controller.read(cx);
                let menu_open = context_menu_host.read(cx).is_open();
                web_pet_layer_visibility(
                    ctrl.is_window_visible(),
                    ctrl.settings.species.is_visible(),
                    ctrl.runtime.habitat == PetHabitatMode::FreeRoam,
                    ctrl.modal_open,
                    menu_open,
                )
            };
            pet_overlay.update(cx, |ov, cx| {
                ov.set_floating_window_active(!handoff_to_overlay, cx);
            });
            let ctrl = pet_controller.read(cx);

            let mut cache = self.cache.borrow_mut();
            if cache.layer_visible != layer_visible {
                cache.layer_visible = layer_visible;
                let _ = self
                    .layer
                    .style()
                    .set_property("display", if layer_visible { "block" } else { "none" });
            }
            if !layer_visible {
                if cache.toy_visible {
                    cache.toy_visible = false;
                    let _ = self.toy_canvas.style().set_property("display", "none");
                }
                if cache.bubble_text.is_some() {
                    cache.bubble_text = None;
                    let _ = self.bubble_el.style().set_property("display", "none");
                }
                if cache.tooltip_text.is_some() {
                    cache.tooltip_text = None;
                    let _ = self.tooltip_el.style().set_property("display", "none");
                }
                return;
            }

            let dpr = web_sys::window()
                .map(|w| w.device_pixel_ratio().max(1.0))
                .unwrap_or(1.0);
            let win_size = Self::viewport_size_px();
            let rem_scale = ctrl.rem_scale.clamp(0.5, 4.0);
            let pet_w = (ROAM_PET_BASE_W_PX * rem_scale).round().max(1.0);
            let pet_h = (ROAM_PET_BASE_H_PX * rem_scale).round().max(1.0);
            let (left_px, top_px) = ctrl.runtime.clamped_pixel_pos(win_size, (pet_w, pet_h));

            let logical_u32 = (pet_w as u32, pet_h as u32);
            let backing_w = ((f64::from(pet_w) * dpr).ceil() as u32).max(1);
            let backing_h = ((f64::from(pet_h) * dpr).ceil() as u32).max(1);
            if cache.pet_logical_size != logical_u32
                || cache.pet_backing_size != (backing_w, backing_h)
            {
                cache.pet_logical_size = logical_u32;
                cache.pet_backing_size = (backing_w, backing_h);
                self.pet_canvas.set_width(backing_w);
                self.pet_canvas.set_height(backing_h);
                let st = self.pet_canvas.style();
                let _ = st.set_property("width", &format!("{pet_w:.0}px"));
                let _ = st.set_property("height", &format!("{pet_h:.0}px"));
            }

            let pos_i32 = (left_px.round() as i32, top_px.round() as i32);
            if cache.pet_pos_px != pos_i32 {
                cache.pet_pos_px = pos_i32;
                let _ = self.pet_canvas.style().set_property(
                    "transform",
                    &format!("translate3d({}px, {}px, 0)", pos_i32.0, pos_i32.1),
                );
            }

            if cache.dragging != ctrl.runtime.dragging {
                cache.dragging = ctrl.runtime.dragging;
                let _ = self.pet_canvas.style().set_property(
                    "cursor",
                    if ctrl.runtime.dragging {
                        "grabbing"
                    } else {
                        "grab"
                    },
                );
            }

            let theme = cx.theme();
            let colors = theme.colors;
            let is_dark = theme.is_dark();
            let frame = capture_roam_frame(ctrl, is_dark, self.hovered.get());

            // Paint pet frame onto the small Canvas 2D surface
            let _ = self.pet_ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
            self.pet_ctx
                .clear_rect(0.0, 0.0, f64::from(pet_w), f64::from(pet_h));
            {
                let mut draw_target = Canvas2dDrawTarget { ctx: &self.pet_ctx };
                paint_pet_scene_to(&frame.params, pet_w, pet_h, &mut draw_target);
            }

            // Thrown standalone toy canvas
            if let Some(toy) = frame.active_toy {
                let (min_x, max_x, min_y, max_y) =
                    PetRuntimeState::safe_area_px(win_size, (pet_w, pet_h));
                let span_x = (max_x - min_x).max(1.0);
                let span_y = (max_y - min_y).max(1.0);
                let interp_x =
                    toy.origin_norm.0 + (toy.pos_norm.0 - toy.origin_norm.0) * toy.arc_progress;
                let interp_y =
                    toy.origin_norm.1 + (toy.pos_norm.1 - toy.origin_norm.1) * toy.arc_progress;
                let arc_lift = if toy.arc_progress < 1.0 {
                    -(toy.arc_progress * std::f32::consts::PI).sin() * 44.0 * rem_scale
                } else {
                    0.0
                };
                let toy_size = (22.0 * rem_scale).round().max(8.0);
                let toy_left =
                    (min_x + interp_x * span_x + pet_w * 0.5 - toy_size * 0.5).round() as i32;
                let toy_top = (min_y + interp_y * span_y + pet_h * 0.72 - toy_size * 0.5 + arc_lift)
                    .round() as i32;
                let toy_bw = ((f64::from(toy_size) * dpr).ceil() as u32).max(1);
                if !cache.toy_visible {
                    cache.toy_visible = true;
                    let _ = self.toy_canvas.style().set_property("display", "block");
                }
                if cache.toy_backing_size != (toy_bw, toy_bw) {
                    cache.toy_backing_size = (toy_bw, toy_bw);
                    self.toy_canvas.set_width(toy_bw);
                    self.toy_canvas.set_height(toy_bw);
                    let st = self.toy_canvas.style();
                    let _ = st.set_property("width", &format!("{toy_size:.0}px"));
                    let _ = st.set_property("height", &format!("{toy_size:.0}px"));
                }
                if cache.toy_pos_px != (toy_left, toy_top) {
                    cache.toy_pos_px = (toy_left, toy_top);
                    let _ = self.toy_canvas.style().set_property(
                        "transform",
                        &format!("translate3d({toy_left}px, {toy_top}px, 0)"),
                    );
                }
                let _ = self.toy_ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
                self.toy_ctx
                    .clear_rect(0.0, 0.0, f64::from(toy_size), f64::from(toy_size));
                let mut toy_target = Canvas2dDrawTarget { ctx: &self.toy_ctx };
                paint_standalone_toy_to(
                    ctrl.settings.species,
                    toy.spin,
                    is_dark,
                    toy_size,
                    toy_size,
                    &mut toy_target,
                );
            } else if cache.toy_visible {
                cache.toy_visible = false;
                let _ = self.toy_canvas.style().set_property("display", "none");
            }

            // Update theme colors on popup DOM elements only when theme changes
            let popup_key = (
                hsla_to_css(colors.popover),
                hsla_to_css(colors.popover_foreground),
                hsla_to_css(colors.border),
            );
            if cache.popup_css_key.as_ref() != Some(&popup_key) {
                for el in [&self.bubble_el, &self.tooltip_el] {
                    let st = el.style();
                    let _ = st.set_property("background", &popup_key.0);
                    let _ = st.set_property("color", &popup_key.1);
                    let _ = st.set_property("border-color", &popup_key.2);
                }
                cache.popup_css_key = Some(popup_key);
            }

            // Speech bubble DOM element
            let bubble_text = frame.bubble_text;
            let bubble_actionable = frame.bubble_actionable;
            if let Some(msg) = bubble_text {
                let align = bubble_horizontal_align(left_px, win_size.0);
                let place_below = top_px < 72.0;
                let bubble_y = if place_below {
                    (top_px + pet_h + 4.0).round() as i32
                } else {
                    (top_px - 28.0).round() as i32
                };
                let bubble_x = match align {
                    BubbleHorizontalAlign::Left => left_px.round() as i32,
                    BubbleHorizontalAlign::Center => (left_px - 28.0).round() as i32,
                    BubbleHorizontalAlign::Right => {
                        (left_px + pet_w).min(win_size.0 - 8.0).round() as i32
                    }
                };
                if cache.bubble_text.as_deref() != Some(msg.as_str()) {
                    self.bubble_el.set_text_content(Some(&msg));
                    let _ = self.bubble_el.style().set_property("display", "block");
                    cache.bubble_text = Some(msg);
                }
                if cache.bubble_actionable != bubble_actionable {
                    cache.bubble_actionable = bubble_actionable;
                    let st = self.bubble_el.style();
                    let _ = st.set_property(
                        "pointer-events",
                        if bubble_actionable { "auto" } else { "none" },
                    );
                    let _ = st.set_property(
                        "cursor",
                        if bubble_actionable {
                            "pointer"
                        } else {
                            "default"
                        },
                    );
                }
                let next_pos = (bubble_x, bubble_y, align);
                if cache.bubble_pos != Some(next_pos) {
                    cache.bubble_pos = Some(next_pos);
                    let transform = if align == BubbleHorizontalAlign::Right {
                        format!("translate3d(calc({bubble_x}px - 100%), {bubble_y}px, 0)")
                    } else {
                        format!("translate3d({bubble_x}px, {bubble_y}px, 0)")
                    };
                    let _ = self.bubble_el.style().set_property("transform", &transform);
                }
            } else if cache.bubble_text.is_some() {
                cache.bubble_text = None;
                cache.bubble_pos = None;
                let _ = self.bubble_el.style().set_property("display", "none");
            }

            // Hover tooltip DOM element
            if let Some(tip) = frame.tooltip_text {
                if cache.tooltip_text.as_deref() != Some(tip.as_str()) {
                    self.tooltip_el.set_text_content(Some(&tip));
                    let _ = self.tooltip_el.style().set_property("display", "block");
                    cache.tooltip_text = Some(tip);
                }
                let tip_x = (left_px + pet_w * 0.5)
                    .clamp(8.0, (win_size.0 - 8.0).max(8.0))
                    .round() as i32;
                let tip_y = if top_px < 52.0 {
                    (top_px + pet_h + 6.0).round() as i32
                } else {
                    (top_px - 26.0).round() as i32
                };
                if cache.tooltip_pos != Some((tip_x, tip_y)) {
                    cache.tooltip_pos = Some((tip_x, tip_y));
                    let _ = self.tooltip_el.style().set_property(
                        "transform",
                        &format!("translate3d(calc({tip_x}px - 50%), {tip_y}px, 0)"),
                    );
                }
            } else if cache.tooltip_text.is_some() {
                cache.tooltip_text = None;
                cache.tooltip_pos = None;
                let _ = self.tooltip_el.style().set_property("display", "none");
            }
        }
    }

    impl Drop for WebPetCanvasHost {
        fn drop(&mut self) {
            self.layer.remove();
        }
    }

    pub(crate) fn apply_dom_command(
        cmd: WebPetDomCommand,
        pet_controller: &Entity<PetController>,
        pet_overlay: &Entity<PetRoamOverlayView>,
        context_menu_host: &Entity<WebPetContextMenuHost>,
        canvas_host: &WebPetCanvasHost,
        window: &mut Window,
        cx: &mut App,
    ) {
        let win_size = WebPetCanvasHost::viewport_size_px();
        match cmd {
            WebPetDomCommand::PointerDown { x, y, click_count } => {
                pet_controller.update(cx, |ctrl, cx| {
                    let rem_scale = ctrl.rem_scale.clamp(0.5, 4.0);
                    let pet_size = (
                        (ROAM_PET_BASE_W_PX * rem_scale).round().max(1.0),
                        (ROAM_PET_BASE_H_PX * rem_scale).round().max(1.0),
                    );
                    let (left_px, top_px) = ctrl.runtime.clamped_pixel_pos(win_size, pet_size);
                    let rel_x = ((x - left_px) / pet_size.0).clamp(0.0, 1.0);
                    let rel_y = ((y - top_px) / pet_size.1).clamp(0.0, 1.0);
                    let zone = detect_touch_zone(rel_x, rel_y, ctrl.runtime.facing);
                    ctrl.handle_roam_mouse_down_with_meta((x, y), click_count, zone, cx);
                });
            }
            WebPetDomCommand::PointerMove { x, y } => {
                pet_controller.update(cx, |ctrl, cx| {
                    ctrl.handle_window_mouse_move((x, y), win_size, cx);
                });
            }
            WebPetDomCommand::PointerUp { x, y } => {
                pet_controller.update(cx, |ctrl, cx| {
                    ctrl.handle_window_mouse_up((x, y), win_size, cx);
                });
            }
            WebPetDomCommand::HoverChanged => {
                canvas_host.sync(pet_controller, pet_overlay, context_menu_host, cx);
            }
            WebPetDomCommand::Wheel(delta_y) => {
                pet_controller.update(cx, |ctrl, cx| {
                    ctrl.handle_scroll_tickle(delta_y, cx);
                });
            }
            WebPetDomCommand::ContextMenu { x, y } => {
                context_menu_host.update(cx, |host, cx| {
                    host.open_at(point(px(x), px(y)), Anchor::TopLeft, window, cx);
                });
            }
            WebPetDomCommand::RallyToy => {
                pet_controller.update(cx, |ctrl, cx| {
                    ctrl.rally_toy(cx);
                });
            }
            WebPetDomCommand::ActivateBubble => {
                pet_controller.update(cx, |ctrl, cx| {
                    ctrl.activate_bubble_action(cx);
                });
            }
            WebPetDomCommand::VisibilityChanged(visible) => {
                pet_controller.update(cx, |ctrl, cx| {
                    ctrl.set_window_visible(visible, cx);
                });
            }
            WebPetDomCommand::WindowFocusChanged(active) => {
                pet_controller.update(cx, |ctrl, cx| {
                    ctrl.set_window_active(active, cx);
                });
            }
            WebPetDomCommand::ViewportResized => {
                canvas_host.sync(pet_controller, pet_overlay, context_menu_host, cx);
            }
        }
    }
}

#[cfg(target_family = "wasm")]
pub(crate) use wasm_host::{WebPetCanvasHost, apply_dom_command};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsla_to_css_formats_opaque_and_translucent_colors() {
        let opaque = Hsla::from(gpui_kit::rgb(0xFF8040));
        assert_eq!(hsla_to_css(opaque), "rgba(255,128,64,1.0000)");
        let translucent = opaque.opacity(0.5);
        assert_eq!(hsla_to_css(translucent), "rgba(255,128,64,0.5000)");
    }

    #[test]
    fn canvas_gradient_endpoints_match_css_linear_gradient_axes() {
        // 180 deg points top -> bottom.
        let (x0, y0, x1, y1) = canvas_gradient_endpoints(180.0, 0.0, 10.0, 40.0, 50.0);
        assert!((x0 - 20.0).abs() < 1e-3 && (x1 - 20.0).abs() < 1e-3);
        assert!((y0 - 10.0).abs() < 1e-3 && (y1 - 50.0).abs() < 1e-3);

        // 90 deg points left -> right.
        let (x0, y0, x1, y1) = canvas_gradient_endpoints(90.0, 0.0, 10.0, 40.0, 50.0);
        assert!((y0 - 30.0).abs() < 1e-3 && (y1 - 30.0).abs() < 1e-3);
        assert!((x0 - 0.0).abs() < 1e-3 && (x1 - 40.0).abs() < 1e-3);
    }

    #[test]
    fn web_pet_layer_hands_off_to_overlay_while_context_menu_or_modal_is_open() {
        // Normal roaming: DOM canvas renders pet, in-window overlay stays suppressed.
        assert_eq!(
            web_pet_layer_visibility(true, true, true, false, false),
            (true, false)
        );
        // Right-click context menu open: DOM canvas hides, overlay renders pet behind menu.
        assert_eq!(
            web_pet_layer_visibility(true, true, true, false, true),
            (false, true)
        );
        // Modal/dialog open: DOM canvas hides, overlay renders pet behind modal.
        assert_eq!(
            web_pet_layer_visibility(true, true, true, true, false),
            (false, true)
        );
        // Tab hidden, pet disabled, or docked: both layers stay hidden.
        assert_eq!(
            web_pet_layer_visibility(false, true, true, false, true),
            (false, false)
        );
        assert_eq!(
            web_pet_layer_visibility(true, false, true, false, true),
            (false, false)
        );
        assert_eq!(
            web_pet_layer_visibility(true, true, false, false, true),
            (false, false)
        );
    }
}
