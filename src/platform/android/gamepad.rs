//! Physical gamepad state tracker for Android (Bluetooth / USB HID controllers).
//! Applies radial stick deadzones, normalizes Y-axis polarity, latches sub-frame taps, and synthesizes UI navigation pulses.

#![allow(dead_code)]

pub const KEYCODE_DPAD_UP: i32 = 19;
pub const KEYCODE_DPAD_DOWN: i32 = 20;
pub const KEYCODE_DPAD_LEFT: i32 = 21;
pub const KEYCODE_DPAD_RIGHT: i32 = 22;
pub const KEYCODE_DPAD_CENTER: i32 = 23;

pub const KEYCODE_BUTTON_A: i32 = 96;
pub const KEYCODE_BUTTON_B: i32 = 97;
pub const KEYCODE_BUTTON_X: i32 = 99;
pub const KEYCODE_BUTTON_Y: i32 = 100;
pub const KEYCODE_BUTTON_L1: i32 = 102;
pub const KEYCODE_BUTTON_R1: i32 = 103;
pub const KEYCODE_BUTTON_L2: i32 = 104;
pub const KEYCODE_BUTTON_R2: i32 = 105;
pub const KEYCODE_BUTTON_THUMBL: i32 = 106;
pub const KEYCODE_BUTTON_THUMBR: i32 = 107;
pub const KEYCODE_BUTTON_START: i32 = 108;
pub const KEYCODE_BUTTON_SELECT: i32 = 109;
pub const KEYCODE_BUTTON_MODE: i32 = 110;

const STICK_DEADZONE: f32 = 0.15;

#[inline]
fn apply_radial_deadzone(x: f32, y: f32, deadzone: f32) -> (f32, f32) {
    let mag = x.hypot(y);
    if mag <= deadzone {
        (0.0, 0.0)
    } else {
        let scaled = ((mag - deadzone) / (1.0 - deadzone)).clamp(0.0, 1.0);
        ((x / mag) * scaled, (y / mag) * scaled)
    }
}

#[derive(Clone, Copy, Default)]
struct ButtonFlags {
    south: bool,
    east: bool,
    west: bool,
    north: bool,
    lb: bool,
    rb: bool,
    lt_digital: bool,
    rt_digital: bool,
    l3: bool,
    r3: bool,
    start: bool,
    select: bool,
    dpad_up: bool,
    dpad_down: bool,
    dpad_left: bool,
    dpad_right: bool,
}

#[derive(Clone, Copy, Default)]
pub struct AndroidGamepadSnapshot {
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
    pub left_trigger_just_pressed: bool,
    pub right_trigger_just_pressed: bool,
}

#[derive(Default)]
pub struct AndroidGamepadState {
    pub connected: bool,
    left_stick_x: f32,
    left_stick_y: f32,
    right_stick_x: f32,
    right_stick_y: f32,
    analog_lt: f32,
    analog_rt: f32,
    hat_up: bool,
    hat_down: bool,
    hat_left: bool,
    hat_right: bool,
    held_keys: ButtonFlags,
    latched: ButtonFlags,
    prev_buttons: ButtonFlags,
    prev_lt_active: bool,
    prev_rt_active: bool,
    stick_nav_held: bool,
    stick_repeat_timer: f32,
}

impl AndroidGamepadState {
    pub fn set_connected(&mut self, connected: bool) {
        self.connected = connected;
        if !connected {
            self.reset_transient();
        }
    }

    pub fn reset_transient(&mut self) {
        self.left_stick_x = 0.0;
        self.left_stick_y = 0.0;
        self.right_stick_x = 0.0;
        self.right_stick_y = 0.0;
        self.analog_lt = 0.0;
        self.analog_rt = 0.0;
        self.hat_up = false;
        self.hat_down = false;
        self.hat_left = false;
        self.hat_right = false;
        self.held_keys = ButtonFlags::default();
        self.latched = ButtonFlags::default();
        self.stick_nav_held = false;
        self.stick_repeat_timer = 0.0;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_axis_event(
        &mut self,
        axis_x: f32,
        axis_y: f32,
        axis_rx: f32,
        axis_ry: f32,
        axis_lt: f32,
        axis_rt: f32,
        hat_x: f32,
        hat_y: f32,
    ) {
        // DLACZEGO: Android MotionEvent reports stick UP as -1.0 and DOWN as +1.0 on both AXIS_Y and AXIS_RZ/AXIS_RY;
        // negate both Y axes so +1.0 means forward / look-up across desktop, PS Vita, and Android.
        let (lx, ly) = apply_radial_deadzone(axis_x, -axis_y, STICK_DEADZONE);
        let (rx, ry) = apply_radial_deadzone(axis_rx, -axis_ry, STICK_DEADZONE);
        self.left_stick_x = lx;
        self.left_stick_y = ly;
        self.right_stick_x = rx;
        self.right_stick_y = ry;
        self.analog_lt = axis_lt.clamp(0.0, 1.0);
        self.analog_rt = axis_rt.clamp(0.0, 1.0);

        let new_hat_up = hat_y < -0.5;
        let new_hat_down = hat_y > 0.5;
        let new_hat_left = hat_x < -0.5;
        let new_hat_right = hat_x > 0.5;
        if new_hat_up && !self.hat_up {
            self.latched.dpad_up = true;
        }
        if new_hat_down && !self.hat_down {
            self.latched.dpad_down = true;
        }
        if new_hat_left && !self.hat_left {
            self.latched.dpad_left = true;
        }
        if new_hat_right && !self.hat_right {
            self.latched.dpad_right = true;
        }
        self.hat_up = new_hat_up;
        self.hat_down = new_hat_down;
        self.hat_left = new_hat_left;
        self.hat_right = new_hat_right;

        if lx != 0.0
            || ly != 0.0
            || rx != 0.0
            || ry != 0.0
            || self.analog_lt > 0.15
            || self.analog_rt > 0.15
            || new_hat_up
            || new_hat_down
            || new_hat_left
            || new_hat_right
        {
            self.connected = true;
        }
    }

    /// Processes a gamepad button or gamepad D-Pad key. Returns `true` if handled as a controller button.
    pub fn handle_key_event(&mut self, key_code: i32, down: bool) -> bool {
        macro_rules! set_btn {
            ($field:ident) => {{
                self.held_keys.$field = down;
                if down {
                    self.latched.$field = true;
                    self.connected = true;
                }
                true
            }};
        }

        match key_code {
            KEYCODE_BUTTON_A | KEYCODE_DPAD_CENTER => set_btn!(south),
            KEYCODE_BUTTON_B => set_btn!(east),
            KEYCODE_BUTTON_X => set_btn!(west),
            KEYCODE_BUTTON_Y => set_btn!(north),
            KEYCODE_BUTTON_L1 => set_btn!(lb),
            KEYCODE_BUTTON_R1 => set_btn!(rb),
            KEYCODE_BUTTON_L2 => set_btn!(lt_digital),
            KEYCODE_BUTTON_R2 => set_btn!(rt_digital),
            KEYCODE_BUTTON_THUMBL => set_btn!(l3),
            KEYCODE_BUTTON_THUMBR => set_btn!(r3),
            KEYCODE_BUTTON_START => set_btn!(start),
            KEYCODE_BUTTON_SELECT | KEYCODE_BUTTON_MODE => set_btn!(select),
            KEYCODE_DPAD_UP => set_btn!(dpad_up),
            KEYCODE_DPAD_DOWN => set_btn!(dpad_down),
            KEYCODE_DPAD_LEFT => set_btn!(dpad_left),
            KEYCODE_DPAD_RIGHT => set_btn!(dpad_right),
            _ => false,
        }
    }

    pub fn step(&mut self, dt: f32) -> AndroidGamepadSnapshot {
        let latched = std::mem::take(&mut self.latched);
        let cur = ButtonFlags {
            south: self.held_keys.south,
            east: self.held_keys.east,
            west: self.held_keys.west,
            north: self.held_keys.north,
            lb: self.held_keys.lb,
            rb: self.held_keys.rb,
            lt_digital: self.held_keys.lt_digital,
            rt_digital: self.held_keys.rt_digital,
            l3: self.held_keys.l3,
            r3: self.held_keys.r3,
            start: self.held_keys.start,
            select: self.held_keys.select,
            dpad_up: self.held_keys.dpad_up || self.hat_up,
            dpad_down: self.held_keys.dpad_down || self.hat_down,
            dpad_left: self.held_keys.dpad_left || self.hat_left,
            dpad_right: self.held_keys.dpad_right || self.hat_right,
        };
        let prev = self.prev_buttons;
        self.prev_buttons = cur;

        let left_trigger = self
            .analog_lt
            .max(if cur.lt_digital { 1.0 } else { 0.0 });
        let right_trigger = self
            .analog_rt
            .max(if cur.rt_digital { 1.0 } else { 0.0 });
        let lt_active = left_trigger > 0.15 || latched.lt_digital;
        let rt_active = right_trigger > 0.15 || latched.rt_digital;
        let left_trigger_just_pressed = lt_active && !self.prev_lt_active;
        let right_trigger_just_pressed = rt_active && !self.prev_rt_active;
        self.prev_lt_active = left_trigger > 0.15;
        self.prev_rt_active = right_trigger > 0.15;

        let stick_active = self.left_stick_x.abs() > 0.55 || self.left_stick_y.abs() > 0.55;
        let mut fire_stick_nav = false;
        if !stick_active {
            if self.left_stick_x.abs() < 0.32 && self.left_stick_y.abs() < 0.32 {
                self.stick_nav_held = false;
                self.stick_repeat_timer = 0.0;
            }
        } else if !self.stick_nav_held {
            self.stick_nav_held = true;
            self.stick_repeat_timer = 0.30;
            fire_stick_nav = true;
        } else {
            self.stick_repeat_timer -= dt;
            if self.stick_repeat_timer <= 0.0 {
                self.stick_repeat_timer = 0.16;
                fire_stick_nav = true;
            }
        }

        let dpad_up_edge = (cur.dpad_up || latched.dpad_up) && !prev.dpad_up;
        let dpad_down_edge = (cur.dpad_down || latched.dpad_down) && !prev.dpad_down;
        let dpad_left_edge = (cur.dpad_left || latched.dpad_left) && !prev.dpad_left;
        let dpad_right_edge = (cur.dpad_right || latched.dpad_right) && !prev.dpad_right;

        AndroidGamepadSnapshot {
            connected: self.connected,
            left_stick_x: self.left_stick_x,
            left_stick_y: self.left_stick_y,
            right_stick_x: self.right_stick_x,
            right_stick_y: self.right_stick_y,
            left_trigger,
            right_trigger,
            btn_south: cur.south,
            btn_east: cur.east,
            btn_west: cur.west,
            btn_north: cur.north,
            btn_lb: cur.lb,
            btn_rb: cur.rb,
            btn_l3: cur.l3,
            btn_r3: cur.r3,
            btn_start: cur.start,
            btn_select: cur.select,
            dpad_up: cur.dpad_up,
            dpad_down: cur.dpad_down,
            dpad_left: cur.dpad_left,
            dpad_right: cur.dpad_right,
            south_just_pressed: (cur.south || latched.south) && !prev.south,
            east_just_pressed: (cur.east || latched.east) && !prev.east,
            west_just_pressed: (cur.west || latched.west) && !prev.west,
            north_just_pressed: (cur.north || latched.north) && !prev.north,
            lb_just_pressed: (cur.lb || latched.lb) && !prev.lb,
            rb_just_pressed: (cur.rb || latched.rb) && !prev.rb,
            l3_just_pressed: (cur.l3 || latched.l3) && !prev.l3,
            r3_just_pressed: (cur.r3 || latched.r3) && !prev.r3,
            start_just_pressed: (cur.start || latched.start) && !prev.start,
            select_just_pressed: (cur.select || latched.select) && !prev.select,
            dpad_up_just_pressed: dpad_up_edge,
            dpad_down_just_pressed: dpad_down_edge,
            dpad_left_just_pressed: dpad_left_edge,
            dpad_right_just_pressed: dpad_right_edge,
            menu_up: dpad_up_edge || (fire_stick_nav && self.left_stick_y > 0.55),
            menu_down: dpad_down_edge || (fire_stick_nav && self.left_stick_y < -0.55),
            menu_left: dpad_left_edge || (fire_stick_nav && self.left_stick_x < -0.55),
            menu_right: dpad_right_edge || (fire_stick_nav && self.left_stick_x > 0.55),
            left_trigger_just_pressed,
            right_trigger_just_pressed,
        }
    }
}
