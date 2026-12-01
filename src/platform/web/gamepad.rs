//! Browser Gamepad API deadzone normalization, edge detection, and menu navigation repeat.
//! Mirrors `platform::desktop::gamepad` semantics so WASM controllers match native PC behavior.

pub const GP_SOUTH: u32 = 1 << 0;
pub const GP_EAST: u32 = 1 << 1;
pub const GP_WEST: u32 = 1 << 2;
pub const GP_NORTH: u32 = 1 << 3;
pub const GP_LB: u32 = 1 << 4;
pub const GP_RB: u32 = 1 << 5;
pub const GP_L3: u32 = 1 << 6;
pub const GP_R3: u32 = 1 << 7;
pub const GP_START: u32 = 1 << 8;
pub const GP_SELECT: u32 = 1 << 9;
pub const GP_DPAD_UP: u32 = 1 << 10;
pub const GP_DPAD_DOWN: u32 = 1 << 11;
pub const GP_DPAD_LEFT: u32 = 1 << 12;
pub const GP_DPAD_RIGHT: u32 = 1 << 13;

#[inline]
pub fn apply_radial_deadzone(x: f32, y: f32, deadzone: f32) -> (f32, f32) {
    let mag = x.hypot(y);
    if mag <= deadzone {
        (0.0, 0.0)
    } else {
        let scaled = ((mag - deadzone) / (1.0 - deadzone)).clamp(0.0, 1.0);
        ((x / mag) * scaled, (y / mag) * scaled)
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct WebGamepadFrame {
    pub connected: bool,
    pub left_stick_x: f32,
    pub left_stick_y: f32,
    pub right_stick_x: f32,
    pub right_stick_y: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub btn_south: bool,
    pub btn_east: bool,
    pub btn_west: bool,
    pub btn_north: bool,
    pub btn_lb: bool,
    pub btn_rb: bool,
    pub btn_l3: bool,
    pub btn_r3: bool,
    pub btn_start: bool,
    pub btn_select: bool,
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub dpad_right: bool,
    pub south_just_pressed: bool,
    pub east_just_pressed: bool,
    pub west_just_pressed: bool,
    pub north_just_pressed: bool,
    pub lb_just_pressed: bool,
    pub rb_just_pressed: bool,
    pub l3_just_pressed: bool,
    pub r3_just_pressed: bool,
    pub start_just_pressed: bool,
    pub select_just_pressed: bool,
    pub dpad_up_just_pressed: bool,
    pub dpad_down_just_pressed: bool,
    pub dpad_left_just_pressed: bool,
    pub dpad_right_just_pressed: bool,
    pub menu_up: bool,
    pub menu_down: bool,
    pub menu_left: bool,
    pub menu_right: bool,
    pub right_trigger_just_pressed: bool,
    pub left_trigger_just_pressed: bool,
}

#[derive(Debug)]
pub struct WebGamepadState {
    raw_connected: bool,
    raw_lx: f32,
    raw_ly: f32,
    raw_rx: f32,
    raw_ry: f32,
    raw_lt: f32,
    raw_rt: f32,
    raw_mask: u32,
    prev_mask: u32,
    prev_lt: f32,
    prev_rt: f32,
    deadzone: f32,
    stick_nav_held: bool,
    stick_repeat_timer: f32,
    dpad_nav_held: bool,
    dpad_repeat_timer: f32,
}

impl Default for WebGamepadState {
    fn default() -> Self {
        Self {
            raw_connected: false,
            raw_lx: 0.0,
            raw_ly: 0.0,
            raw_rx: 0.0,
            raw_ry: 0.0,
            raw_lt: 0.0,
            raw_rt: 0.0,
            raw_mask: 0,
            prev_mask: 0,
            prev_lt: 0.0,
            prev_rt: 0.0,
            deadzone: 0.15,
            stick_nav_held: false,
            stick_repeat_timer: 0.0,
            dpad_nav_held: false,
            dpad_repeat_timer: 0.0,
        }
    }
}

impl WebGamepadState {
    #[allow(clippy::too_many_arguments)]
    pub fn set_raw(
        &mut self,
        connected: bool,
        lx: f32,
        ly: f32,
        rx: f32,
        ry: f32,
        lt: f32,
        rt: f32,
        buttons_mask: u32,
    ) {
        self.raw_connected = connected;
        if connected {
            self.raw_lx = lx.clamp(-1.0, 1.0);
            self.raw_ly = ly.clamp(-1.0, 1.0);
            self.raw_rx = rx.clamp(-1.0, 1.0);
            self.raw_ry = ry.clamp(-1.0, 1.0);
            self.raw_lt = lt.clamp(0.0, 1.0);
            self.raw_rt = rt.clamp(0.0, 1.0);
            self.raw_mask = buttons_mask;
        } else {
            self.raw_lx = 0.0;
            self.raw_ly = 0.0;
            self.raw_rx = 0.0;
            self.raw_ry = 0.0;
            self.raw_lt = 0.0;
            self.raw_rt = 0.0;
            self.raw_mask = 0;
        }
    }

    pub fn update(&mut self, dt: f32) -> WebGamepadFrame {
        if !self.raw_connected {
            self.prev_mask = 0;
            self.prev_lt = 0.0;
            self.prev_rt = 0.0;
            self.stick_nav_held = false;
            self.stick_repeat_timer = 0.0;
            self.dpad_nav_held = false;
            self.dpad_repeat_timer = 0.0;
            return WebGamepadFrame::default();
        }

        let (lx, ly) = apply_radial_deadzone(self.raw_lx, self.raw_ly, self.deadzone);
        let (rx, ry) = apply_radial_deadzone(self.raw_rx, self.raw_ry, self.deadzone);
        let lt = if self.raw_lt > 0.05 { self.raw_lt } else { 0.0 };
        let rt = if self.raw_rt > 0.05 { self.raw_rt } else { 0.0 };
        let mask = self.raw_mask;
        let just_mask = mask & !self.prev_mask;

        let stick_active = lx.abs() > 0.55 || ly.abs() > 0.55;
        let mut fire_stick = false;
        if !stick_active {
            if lx.abs() < 0.32 && ly.abs() < 0.32 {
                self.stick_nav_held = false;
                self.stick_repeat_timer = 0.0;
            }
        } else if !self.stick_nav_held {
            self.stick_nav_held = true;
            self.stick_repeat_timer = 0.30;
            fire_stick = true;
        } else {
            self.stick_repeat_timer -= dt;
            if self.stick_repeat_timer <= 0.0 {
                self.stick_repeat_timer = 0.16;
                fire_stick = true;
            }
        }

        let dpad_mask = GP_DPAD_UP | GP_DPAD_DOWN | GP_DPAD_LEFT | GP_DPAD_RIGHT;
        let dpad_active = (mask & dpad_mask) != 0;
        let mut fire_dpad_repeat = false;
        if !dpad_active {
            self.dpad_nav_held = false;
            self.dpad_repeat_timer = 0.0;
        } else if !self.dpad_nav_held {
            self.dpad_nav_held = true;
            self.dpad_repeat_timer = 0.30;
        } else {
            self.dpad_repeat_timer -= dt;
            if self.dpad_repeat_timer <= 0.0 {
                self.dpad_repeat_timer = 0.16;
                fire_dpad_repeat = true;
            }
        }

        let dpad_up_just = (just_mask & GP_DPAD_UP) != 0;
        let dpad_down_just = (just_mask & GP_DPAD_DOWN) != 0;
        let dpad_left_just = (just_mask & GP_DPAD_LEFT) != 0;
        let dpad_right_just = (just_mask & GP_DPAD_RIGHT) != 0;

        let frame = WebGamepadFrame {
            connected: true,
            left_stick_x: lx,
            left_stick_y: ly,
            right_stick_x: rx,
            right_stick_y: ry,
            left_trigger: lt,
            right_trigger: rt,
            btn_south: (mask & GP_SOUTH) != 0,
            btn_east: (mask & GP_EAST) != 0,
            btn_west: (mask & GP_WEST) != 0,
            btn_north: (mask & GP_NORTH) != 0,
            btn_lb: (mask & GP_LB) != 0,
            btn_rb: (mask & GP_RB) != 0,
            btn_l3: (mask & GP_L3) != 0,
            btn_r3: (mask & GP_R3) != 0,
            btn_start: (mask & GP_START) != 0,
            btn_select: (mask & GP_SELECT) != 0,
            dpad_up: (mask & GP_DPAD_UP) != 0,
            dpad_down: (mask & GP_DPAD_DOWN) != 0,
            dpad_left: (mask & GP_DPAD_LEFT) != 0,
            dpad_right: (mask & GP_DPAD_RIGHT) != 0,
            south_just_pressed: (just_mask & GP_SOUTH) != 0,
            east_just_pressed: (just_mask & GP_EAST) != 0,
            west_just_pressed: (just_mask & GP_WEST) != 0,
            north_just_pressed: (just_mask & GP_NORTH) != 0,
            lb_just_pressed: (just_mask & GP_LB) != 0,
            rb_just_pressed: (just_mask & GP_RB) != 0,
            l3_just_pressed: (just_mask & GP_L3) != 0,
            r3_just_pressed: (just_mask & GP_R3) != 0,
            start_just_pressed: (just_mask & GP_START) != 0,
            select_just_pressed: (just_mask & GP_SELECT) != 0,
            dpad_up_just_pressed: dpad_up_just,
            dpad_down_just_pressed: dpad_down_just,
            dpad_left_just_pressed: dpad_left_just,
            dpad_right_just_pressed: dpad_right_just,
            menu_up: dpad_up_just
                || (fire_dpad_repeat && (mask & GP_DPAD_UP) != 0)
                || (fire_stick && ly > 0.55),
            menu_down: dpad_down_just
                || (fire_dpad_repeat && (mask & GP_DPAD_DOWN) != 0)
                || (fire_stick && ly < -0.55),
            menu_left: dpad_left_just
                || (fire_dpad_repeat && (mask & GP_DPAD_LEFT) != 0)
                || (fire_stick && lx < -0.55),
            menu_right: dpad_right_just
                || (fire_dpad_repeat && (mask & GP_DPAD_RIGHT) != 0)
                || (fire_stick && lx > 0.55),
            right_trigger_just_pressed: rt > 0.15 && self.prev_rt <= 0.15,
            left_trigger_just_pressed: lt > 0.15 && self.prev_lt <= 0.15,
        };

        self.prev_mask = mask;
        self.prev_lt = lt;
        self.prev_rt = rt;
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radial_deadzone_zeroes_drift_and_scales_full_deflection() {
        assert_eq!(apply_radial_deadzone(0.08, -0.08, 0.15), (0.0, 0.0));
        let (x, y) = apply_radial_deadzone(1.0, 0.0, 0.15);
        assert!((x - 1.0).abs() < 1e-5);
        assert!(y.abs() < 1e-5);
    }

    #[test]
    fn tracks_connected_edges_stick_repeat_and_disconnect_reset() {
        let mut gp = WebGamepadState::default();
        gp.set_raw(true, 0.0, 0.9, 0.0, 0.0, 0.0, 0.8, GP_SOUTH | GP_L3);
        let f1 = gp.update(0.016);
        assert!(f1.connected);
        assert!(f1.south_just_pressed);
        assert!(f1.l3_just_pressed);
        assert!(f1.right_trigger_just_pressed);
        assert!(f1.menu_up);

        // Held next frame: edges clear, repeat not yet due
        let f2 = gp.update(0.10);
        assert!(!f2.south_just_pressed);
        assert!(!f2.right_trigger_just_pressed);
        assert!(!f2.menu_up);

        // After initial 0.30s delay, stick menu repeat fires
        let f3 = gp.update(0.25);
        assert!(f3.menu_up);

        // Disconnecting clears everything cleanly
        gp.set_raw(false, 0.9, 0.9, 0.0, 0.0, 1.0, 1.0, GP_SOUTH);
        let f4 = gp.update(0.016);
        assert!(!f4.connected);
        assert!(!f4.btn_south);
        assert_eq!(f4.left_stick_x, 0.0);
    }
}
