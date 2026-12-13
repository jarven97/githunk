use std::f32::consts::TAU;

pub const CURSOR_LOOK_RADIUS_PX: f32 = 220.0;
const GRAVITY_PX_PER_SEC2: f32 = 360.0;

/// Second-order damped spring for organic squash/stretch, ear lag, and pendulum drag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring1D {
    pub value: f32,
    pub velocity: f32,
    target: f32,
}

impl Default for Spring1D {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl Spring1D {
    pub const fn new(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
        }
    }

    pub fn impulse(&mut self, dv: f32) {
        if dv.is_finite() {
            self.velocity = (self.velocity + dv).clamp(-40.0, 40.0);
        }
    }

    pub fn step(&mut self, target: f32, stiffness: f32, damping: f32, dt: f32) {
        self.target = target;
        let dt = dt.clamp(0.001, 0.05);
        let force = (target - self.value) * stiffness;
        self.velocity += force * dt;
        let damp = (-damping * dt).exp();
        self.velocity = (self.velocity * damp).clamp(-45.0, 45.0);
        self.value += self.velocity * dt;
        if !self.value.is_finite() {
            self.value = target;
            self.velocity = 0.0;
        }
    }

    pub fn is_settled(&self, target: f32, eps: f32) -> bool {
        (self.value - target).abs() <= eps && self.velocity.abs() <= eps * 4.0
    }

    pub fn is_settled_at_target(&self, eps: f32) -> bool {
        self.is_settled(self.target, eps)
    }
}

/// Real-time continuous physical state driving the 2D puppet rig.
#[derive(Clone, Debug)]
pub struct PetPhysicsState {
    pub squash_x: Spring1D,
    pub squash_y: Spring1D,
    /// Vertical lift above rest ground plane in normalized units [0.0 = ground, >0 = airborne].
    pub jump_y: f32,
    pub jump_vel: f32,
    pub pendulum_angle: Spring1D,
    pub ear_l: Spring1D,
    pub ear_r: Spring1D,
    pub head_tilt: Spring1D,
    pub head_nod: Spring1D,
    pub look_x: f32,
    pub look_y: f32,
    look_target_x: f32,
    look_target_y: f32,
    pub tail_phase: f32,
    pub scarf_wave_phase: f32,
    pub breath_phase: f32,
    blink_countdown: f32,
    blink_progress: f32,
    pending_double_blink: bool,
    rub_last_x: Option<f32>,
    rub_last_dir: i8,
    pub rub_energy: f32,
    pub landing_dust_timer: f32,
    prev_drag_cursor_x: Option<f32>,
    drag_pendulum_target: f32,
    pub cursor_near: bool,
    rng_state: u64,
}

impl Default for PetPhysicsState {
    fn default() -> Self {
        Self::new()
    }
}

impl PetPhysicsState {
    pub fn new() -> Self {
        Self {
            squash_x: Spring1D::new(1.0),
            squash_y: Spring1D::new(1.0),
            jump_y: 0.0,
            jump_vel: 0.0,
            pendulum_angle: Spring1D::new(0.0),
            ear_l: Spring1D::new(0.0),
            ear_r: Spring1D::new(0.0),
            head_tilt: Spring1D::new(0.0),
            head_nod: Spring1D::new(0.0),
            look_x: 0.0,
            look_y: 0.0,
            look_target_x: 0.0,
            look_target_y: 0.0,
            tail_phase: 0.0,
            scarf_wave_phase: 0.0,
            breath_phase: 0.0,
            blink_countdown: 3.1,
            blink_progress: 0.0,
            pending_double_blink: false,
            rub_last_x: None,
            rub_last_dir: 0,
            rub_energy: 0.0,
            landing_dust_timer: 0.0,
            prev_drag_cursor_x: None,
            drag_pendulum_target: 0.0,
            cursor_near: false,
            rng_state: 0x6A09_E667_F3BC_C909,
        }
    }

    pub fn set_rng_seed(&mut self, seed: u64) {
        self.rng_state = if seed == 0 { 1 } else { seed };
    }

    fn next_f32(&mut self) -> f32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        ((x >> 40) as f32) / ((1u64 << 24) as f32)
    }

    /// Returns physiological eyelid closure [0.0 = open, 1.0 = closed].
    pub fn blink_amount(&self) -> f32 {
        if self.blink_progress <= 0.0 {
            return 0.0;
        }
        // 0.00..0.09s close, 0.09..0.20s reopen
        if self.blink_progress < 0.09 {
            (self.blink_progress / 0.09).clamp(0.0, 1.0)
        } else if self.blink_progress < 0.20 {
            (1.0 - (self.blink_progress - 0.09) / 0.11).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn trigger_pet_squish(&mut self) {
        self.squash_x.value = 1.20;
        self.squash_y.value = 0.80;
        self.squash_x.impulse(1.8);
        self.squash_y.impulse(-1.6);
        self.head_nod.impulse(2.8);
        self.ear_l.impulse(-3.2);
        self.ear_r.impulse(-3.2);
    }

    pub fn trigger_jump(&mut self, impulse_norm: f32) {
        self.jump_vel = impulse_norm.max(self.jump_vel);
        self.squash_x.impulse(-2.2);
        self.squash_y.impulse(2.4);
        self.ear_l.impulse(2.5);
        self.ear_r.impulse(2.5);
    }

    pub fn trigger_drop_bounce(&mut self) {
        self.jump_y = 0.08;
        self.jump_vel = -0.35;
        self.squash_x.impulse(2.4);
        self.squash_y.impulse(-2.2);
        self.landing_dust_timer = 0.45;
        self.prev_drag_cursor_x = None;
        self.drag_pendulum_target = 0.0;
    }

    pub fn trigger_ear_twitch(&mut self, left: bool) {
        if left {
            self.ear_l.impulse(5.5);
        } else {
            self.ear_r.impulse(5.5);
        }
    }

    pub fn trigger_startle(&mut self) {
        self.squash_x.value = 0.86;
        self.squash_y.value = 1.18;
        self.jump_y = 0.06;
        self.jump_vel = 1.1;
        self.ear_l.impulse(6.0);
        self.ear_r.impulse(6.0);
        self.head_nod.impulse(-3.5);
    }

    pub fn trigger_trick_spin(&mut self) {
        // Keep the physics impulse gentle so it complements (rather than fights)
        // the keyframed species trick curve in `evaluate_rig`.
        self.squash_x.impulse(1.2);
        self.squash_y.impulse(-1.2);
        self.ear_l.impulse(2.8);
        self.ear_r.impulse(2.8);
    }

    pub fn trigger_munch_nod(&mut self) {
        self.head_nod.impulse(1.8);
        self.squash_x.impulse(0.75);
        self.squash_y.impulse(-0.70);
    }

    pub fn trigger_belly_wiggle(&mut self) {
        self.jump_vel = 1.15;
        self.head_tilt.impulse(3.2);
        self.ear_l.impulse(-3.5);
        self.ear_r.impulse(3.5);
        self.squash_x.impulse(1.8);
        self.squash_y.impulse(-1.6);
    }

    pub fn trigger_tail_startle(&mut self) {
        self.jump_y = 0.08;
        self.jump_vel = 1.65;
        self.head_tilt.impulse(-4.5);
        self.ear_l.impulse(-5.5);
        self.ear_r.impulse(-5.5);
        self.squash_x.value = 0.85;
        self.squash_y.value = 1.20;
    }

    pub fn trigger_scroll_hop(&mut self, up: bool) {
        let dir = if up { 1.0 } else { -1.0 };
        self.jump_vel = self.jump_vel.max(0.85);
        self.head_nod.impulse(dir * 3.0);
        self.ear_l.impulse(2.8);
        self.ear_r.impulse(-2.8);
    }

    pub fn record_drag_cursor_x(&mut self, cursor_x: f32, dt_secs: f32) {
        if let Some(prev) = self.prev_drag_cursor_x {
            let vx = (cursor_x - prev) / dt_secs.max(0.008);
            self.drag_pendulum_target = (-vx * 0.00055).clamp(-0.48, 0.48);
        }
        self.prev_drag_cursor_x = Some(cursor_x);
    }

    pub fn clear_drag_tracking(&mut self) {
        self.prev_drag_cursor_x = None;
        self.drag_pendulum_target = 0.0;
    }

    /// Updates cursor look-at and head-rub gesture detection in local widget or window space.
    /// `pet_center_px` is the pet center in the same coordinate space as `cursor_px`.
    /// Returns `true` when rub energy just crossed activation threshold.
    pub fn update_cursor_attention(
        &mut self,
        cursor_px: Option<(f32, f32)>,
        pet_center_px: (f32, f32),
        pet_size_px: (f32, f32),
        sleeping: bool,
    ) -> bool {
        let Some(cursor) = cursor_px else {
            self.look_target_x = 0.0;
            self.look_target_y = 0.0;
            self.cursor_near = false;
            self.rub_last_x = None;
            self.rub_last_dir = 0;
            return false;
        };

        let dx = cursor.0 - pet_center_px.0;
        let dy = cursor.1 - pet_center_px.1;
        let dist = dx.hypot(dy);
        let was_near = self.cursor_near;
        self.cursor_near = dist <= CURSOR_LOOK_RADIUS_PX;

        if !sleeping && self.cursor_near {
            let weight = (1.0 - dist / CURSOR_LOOK_RADIUS_PX).clamp(0.15, 1.0);
            let norm_x = (dx / (CURSOR_LOOK_RADIUS_PX * 0.55)).clamp(-1.0, 1.0);
            let norm_y = (dy / (CURSOR_LOOK_RADIUS_PX * 0.55)).clamp(-1.0, 1.0);
            self.look_target_x = norm_x * weight;
            self.look_target_y = norm_y * weight;
            if !was_near {
                self.trigger_ear_twitch(dx < 0.0);
            }
        } else {
            self.look_target_x = 0.0;
            self.look_target_y = 0.0;
        }

        // Head-rub detection: cursor oscillates horizontally inside upper 58% of pet bounds
        let half_w = pet_size_px.0 * 0.55;
        let top_min = -pet_size_px.1 * 0.55;
        let top_max = pet_size_px.1 * 0.08;
        let in_head_zone = dx.abs() <= half_w && dy >= top_min && dy <= top_max;

        if !in_head_zone || sleeping {
            self.rub_last_x = None;
            self.rub_last_dir = 0;
            return false;
        }

        let prev_energy = self.rub_energy;
        if let Some(last_x) = self.rub_last_x {
            let step_x = cursor.0 - last_x;
            if step_x.abs() >= 3.0 {
                let dir = if step_x > 0.0 { 1 } else { -1 };
                if self.rub_last_dir != 0 && dir != self.rub_last_dir {
                    self.rub_energy = (self.rub_energy + 0.55).min(2.2);
                    self.squash_x.impulse(0.9);
                    self.squash_y.impulse(-0.9);
                } else {
                    self.rub_energy = (self.rub_energy + (step_x.abs() / 64.0).min(0.18)).min(2.2);
                }
                self.rub_last_dir = dir;
                self.rub_last_x = Some(cursor.0);
            }
        } else {
            self.rub_last_x = Some(cursor.0);
        }
        prev_energy < 1.0 && self.rub_energy >= 1.0
    }

    pub fn is_rubbing_active(&self) -> bool {
        self.rub_energy >= 1.0
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step_physics(
        &mut self,
        dt_secs: f32,
        dragging: bool,
        sleeping: bool,
        tail_speed: f32,
        target_tilt: f32,
        target_nod: f32,
        target_ear_l: f32,
        target_ear_r: f32,
    ) {
        let dt = dt_secs.clamp(0.001, 0.05);

        // Squash & stretch targets: elongated slightly when picked up by scruff
        let (sx_target, sy_target) = if dragging { (0.91, 1.11) } else { (1.0, 1.0) };
        self.squash_x.step(sx_target, 210.0, 13.0, dt);
        self.squash_y.step(sy_target, 210.0, 13.0, dt);

        // Jump arc + gravity bounce
        if self.jump_y > 0.0 || self.jump_vel.abs() > 0.01 {
            self.jump_vel -= (GRAVITY_PX_PER_SEC2 / 110.0) * dt;
            self.jump_y += self.jump_vel * dt;
            if self.jump_y <= 0.0 {
                let impact = (-self.jump_vel).clamp(0.0, 2.5);
                self.jump_y = 0.0;
                self.jump_vel = 0.0;
                if impact > 0.25 {
                    self.squash_x.impulse(impact * 1.15);
                    self.squash_y.impulse(-impact * 1.15);
                    if impact > 0.85 {
                        self.landing_dust_timer = self.landing_dust_timer.max(0.32);
                    }
                }
            }
        }

        // Pendulum tilt when held by scruff
        let pend_target = if dragging {
            self.drag_pendulum_target
        } else {
            0.0
        };
        self.pendulum_angle.step(pend_target, 140.0, 10.5, dt);
        if dragging {
            self.drag_pendulum_target *= (-6.0 * dt).exp();
        }

        // Secondary ear and head springs
        self.ear_l.step(target_ear_l, 180.0, 11.0, dt);
        self.ear_r.step(target_ear_r, 180.0, 11.0, dt);
        self.head_tilt.step(target_tilt, 150.0, 12.0, dt);
        self.head_nod.step(target_nod, 150.0, 12.0, dt);

        // Smooth eye look-at tracking
        let look_lerp = 1.0 - (-12.0 * dt).exp();
        self.look_x += (self.look_target_x - self.look_x) * look_lerp;
        self.look_y += (self.look_target_y - self.look_y) * look_lerp;

        // Continuous cyclic phases
        self.tail_phase = (self.tail_phase + tail_speed * dt) % TAU;
        self.scarf_wave_phase = (self.scarf_wave_phase + (tail_speed * 0.75 + 1.8) * dt) % TAU;
        let breath_rate = if sleeping { 1.1 } else { 1.9 };
        self.breath_phase = (self.breath_phase + breath_rate * dt) % TAU;

        // Physiological blinking
        if sleeping {
            self.blink_progress = 0.0;
            self.pending_double_blink = false;
        } else if self.blink_progress > 0.0 {
            self.blink_progress += dt;
            if self.blink_progress >= 0.20 {
                self.blink_progress = 0.0;
                if self.pending_double_blink {
                    self.pending_double_blink = false;
                    self.blink_countdown = 0.14;
                } else {
                    self.blink_countdown = 2.6 + self.next_f32() * 2.6;
                }
            }
        } else {
            self.blink_countdown -= dt;
            if self.blink_countdown <= 0.0 {
                self.blink_progress = 0.001;
                if !self.pending_double_blink && self.next_f32() < 0.15 {
                    self.pending_double_blink = true;
                }
            }
        }

        // Decay rub energy and landing dust
        if self.rub_energy > 0.0 {
            let decay = if self.cursor_near { 0.85 } else { 1.8 };
            self.rub_energy = (self.rub_energy - decay * dt).max(0.0);
        }
        if self.landing_dust_timer > 0.0 {
            self.landing_dust_timer = (self.landing_dust_timer - dt).max(0.0);
        }
    }

    pub fn has_cursor_look_target(&self) -> bool {
        self.look_target_x.abs() > 0.01 || self.look_target_y.abs() > 0.01
    }

    pub fn clear_cursor_attention(&mut self) {
        self.look_target_x = 0.0;
        self.look_target_y = 0.0;
        self.cursor_near = false;
        self.rub_last_x = None;
        self.rub_last_dir = 0;
        self.rub_energy = 0.0;
    }

    pub fn is_animating_actively(&self) -> bool {
        !self.squash_x.is_settled_at_target(0.008)
            || !self.squash_y.is_settled_at_target(0.008)
            || !self.pendulum_angle.is_settled_at_target(0.008)
            || !self.ear_l.is_settled_at_target(0.015)
            || !self.ear_r.is_settled_at_target(0.015)
            || !self.head_tilt.is_settled_at_target(0.015)
            || !self.head_nod.is_settled_at_target(0.015)
            || (self.look_x - self.look_target_x).abs() > 0.015
            || (self.look_y - self.look_target_y).abs() > 0.015
            || self.jump_y > 0.002
            || self.jump_vel.abs() > 0.02
            || self.rub_energy > 0.2
            || self.landing_dust_timer > 0.0
    }
}
