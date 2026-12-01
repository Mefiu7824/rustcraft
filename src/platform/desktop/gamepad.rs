//! Desktop gamepad input manager powered by `gilrs` (XInput, evdev, HID, force-feedback rumble).
//! Polls connected controllers, applies radial stick deadzones, and synthesizes edge/menu navigation pulses.

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Replay, Ticks};
use gilrs::{Axis, Button, Event, EventType, Gilrs};

/// Applies a smooth radial deadzone so stick deflection ramps continuously from `0.0` to `1.0`.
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

/// Gamepad manager tracking analog axes, button states, deadzones,
/// and edge-triggered click events (`just_pressed`) for menus and gameplay.
pub struct GamepadManager {
    gilrs: Option<Gilrs>,
    pub state: GamepadState,
    prev_state: GamepadState,
    deadzone: f32,
    stick_nav_held: bool,
    stick_repeat_timer: f32,
    active_effect: Option<Effect>,
}

/// Instantaneous gamepad hardware state.
#[derive(Clone, Copy, Default, Debug)]
pub struct GamepadState {
    pub is_connected: bool,

    // Analog stick axes (-1.0 .. 1.0) and analog triggers (0.0 .. 1.0)
    pub left_stick_x: f32,
    pub left_stick_y: f32,
    pub right_stick_x: f32,
    pub right_stick_y: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,

    // Digital button continuous press states
    pub btn_south: bool,  // A / Cross (Jump / UI Confirm)
    pub btn_east: bool,   // B / Circle (Sneak / UI Back)
    pub btn_west: bool,   // X / Square (Drop item / UI Split)
    pub btn_north: bool,  // Y / Triangle (Inventory)
    pub btn_lb: bool,     // L1 / Left Bumper (Previous hotbar slot / Prev tab)
    pub btn_rb: bool,     // R1 / Right Bumper (Next hotbar slot / Next tab)
    pub btn_lt: bool,     // L2 / Left Trigger (Place block)
    pub btn_rt: bool,     // R2 / Right Trigger (Break block / Attack)
    pub btn_l3: bool,     // Left Stick Click (Sprint)
    pub btn_r3: bool,     // Right Stick Click (Toggle fly mode)
    pub btn_start: bool,  // Start / Menu (Pause)
    pub btn_select: bool, // Select / Back (World Map)
    pub dpad_up: bool,    // D-Pad Up
    pub dpad_down: bool,  // D-Pad Down
    pub dpad_left: bool,  // D-Pad Left
    pub dpad_right: bool, // D-Pad Right
}

#[derive(Clone, Copy, Default, Debug)]
pub struct GamepadEvents {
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

impl GamepadManager {
    pub fn new() -> Self {
        let gilrs = match Gilrs::new() {
            Ok(g) => Some(g),
            Err(e) => {
                eprintln!("Gamepad subsystem unavailable or failed to initialize: {e}");
                None
            }
        };

        Self {
            gilrs,
            state: GamepadState::default(),
            prev_state: GamepadState::default(),
            deadzone: 0.15,
            stick_nav_held: false,
            stick_repeat_timer: 0.0,
            active_effect: None,
        }
    }

    pub fn rumble(&mut self, strong: f32, weak: f32, duration_ms: u32) {
        if let Some(gilrs) = &mut self.gilrs {
            let strong_mag = (strong.clamp(0.0, 1.0) * 65535.0) as u16;
            let weak_mag = (weak.clamp(0.0, 1.0) * 65535.0) as u16;
            let duration = Ticks::from_ms(duration_ms.max(20));

            let support_ff: Vec<_> = gilrs
                .gamepads()
                .filter_map(|(id, gp)| if gp.is_ff_supported() { Some(id) } else { None })
                .collect();

            if support_ff.is_empty() {
                return;
            }

            let mut builder = EffectBuilder::new();
            if strong_mag > 0 {
                builder.add_effect(BaseEffect {
                    kind: BaseEffectType::Strong {
                        magnitude: strong_mag,
                    },
                    scheduling: Replay {
                        play_for: duration,
                        ..Default::default()
                    },
                    ..Default::default()
                });
            }
            if weak_mag > 0 {
                builder.add_effect(BaseEffect {
                    kind: BaseEffectType::Weak {
                        magnitude: weak_mag,
                    },
                    scheduling: Replay {
                        play_for: duration,
                        ..Default::default()
                    },
                    ..Default::default()
                });
            }

            builder.gamepads(&support_ff);
            if let Ok(effect) = builder.finish(gilrs) {
                let _ = effect.play();
                self.active_effect = Some(effect);
            }
        }
    }

    /// Updates the gamepad state from `gilrs` events and direct hardware polling.
    pub fn update(&mut self, dt: f32) -> GamepadEvents {
        self.prev_state = self.state;
        let mut sub_frame_press = GamepadState::default();

        if let Some(gilrs) = &mut self.gilrs {
            // Drain event queue and latch sub-frame button taps (<16ms press+release)
            while let Some(Event { id: _, event, .. }) = gilrs.next_event() {
                match event {
                    EventType::ButtonPressed(btn, _) => match btn {
                        Button::South => sub_frame_press.btn_south = true,
                        Button::East => sub_frame_press.btn_east = true,
                        Button::West => sub_frame_press.btn_west = true,
                        Button::North => sub_frame_press.btn_north = true,
                        Button::LeftTrigger => sub_frame_press.btn_lb = true,
                        Button::RightTrigger => sub_frame_press.btn_rb = true,
                        Button::LeftTrigger2 => sub_frame_press.btn_lt = true,
                        Button::RightTrigger2 => sub_frame_press.btn_rt = true,
                        Button::LeftThumb => sub_frame_press.btn_l3 = true,
                        Button::RightThumb => sub_frame_press.btn_r3 = true,
                        Button::Start => sub_frame_press.btn_start = true,
                        Button::Select | Button::Mode => sub_frame_press.btn_select = true,
                        Button::DPadUp => sub_frame_press.dpad_up = true,
                        Button::DPadDown => sub_frame_press.dpad_down = true,
                        Button::DPadLeft => sub_frame_press.dpad_left = true,
                        Button::DPadRight => sub_frame_press.dpad_right = true,
                        _ => {}
                    },
                    EventType::AxisChanged(axis, val, _) => match axis {
                        Axis::DPadX => {
                            if val < -0.5 {
                                sub_frame_press.dpad_left = true;
                            } else if val > 0.5 {
                                sub_frame_press.dpad_right = true;
                            }
                        }
                        Axis::DPadY => {
                            if val > 0.5 {
                                sub_frame_press.dpad_up = true;
                            } else if val < -0.5 {
                                sub_frame_press.dpad_down = true;
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }

            // DLACZEGO: Direct polling from all connected gamepads avoids stuck buttons/axes across window focus switches
            // while supporting multi-dongle setups (e.g. virtual Steam Input + physical controller simultaneously).
            let mut next = GamepadState::default();
            for (_id, gp) in gilrs.gamepads() {
                if !gp.is_connected() {
                    continue;
                }
                next.is_connected = true;

                let (lx, ly) = apply_radial_deadzone(
                    gp.value(Axis::LeftStickX),
                    gp.value(Axis::LeftStickY),
                    self.deadzone,
                );
                let (rx, ry) = apply_radial_deadzone(
                    gp.value(Axis::RightStickX),
                    gp.value(Axis::RightStickY),
                    self.deadzone,
                );
                if lx.hypot(ly) > next.left_stick_x.hypot(next.left_stick_y) {
                    next.left_stick_x = lx;
                    next.left_stick_y = ly;
                }
                if rx.hypot(ry) > next.right_stick_x.hypot(next.right_stick_y) {
                    next.right_stick_x = rx;
                    next.right_stick_y = ry;
                }

                let lt_pressed = gp.is_pressed(Button::LeftTrigger2);
                let rt_pressed = gp.is_pressed(Button::RightTrigger2);
                let lt_val = gp
                    .button_data(Button::LeftTrigger2)
                    .map(|d| d.value())
                    .unwrap_or(0.0)
                    .max(gp.value(Axis::LeftZ).clamp(0.0, 1.0));
                let rt_val = gp
                    .button_data(Button::RightTrigger2)
                    .map(|d| d.value())
                    .unwrap_or(0.0)
                    .max(gp.value(Axis::RightZ).clamp(0.0, 1.0));

                if lt_pressed || lt_val > 0.15 {
                    next.btn_lt = true;
                    next.left_trigger = next
                        .left_trigger
                        .max(if lt_pressed { lt_val.max(1.0) } else { lt_val });
                }
                if rt_pressed || rt_val > 0.15 {
                    next.btn_rt = true;
                    next.right_trigger = next
                        .right_trigger
                        .max(if rt_pressed { rt_val.max(1.0) } else { rt_val });
                }

                next.btn_south |= gp.is_pressed(Button::South);
                next.btn_east |= gp.is_pressed(Button::East);
                next.btn_west |= gp.is_pressed(Button::West);
                next.btn_north |= gp.is_pressed(Button::North);
                next.btn_lb |= gp.is_pressed(Button::LeftTrigger);
                next.btn_rb |= gp.is_pressed(Button::RightTrigger);
                next.btn_l3 |= gp.is_pressed(Button::LeftThumb);
                next.btn_r3 |= gp.is_pressed(Button::RightThumb);
                next.btn_start |= gp.is_pressed(Button::Start);
                next.btn_select |= gp.is_pressed(Button::Select) || gp.is_pressed(Button::Mode);

                let dpad_x = gp.value(Axis::DPadX);
                let dpad_y = gp.value(Axis::DPadY);
                next.dpad_up |= gp.is_pressed(Button::DPadUp) || dpad_y > 0.5;
                next.dpad_down |= gp.is_pressed(Button::DPadDown) || dpad_y < -0.5;
                next.dpad_left |= gp.is_pressed(Button::DPadLeft) || dpad_x < -0.5;
                next.dpad_right |= gp.is_pressed(Button::DPadRight) || dpad_x > 0.5;
            }
            self.state = next;
        }

        // Snappy analog stick repeat for menu navigation (instant on flick, smooth repeat on hold)
        let stick_active =
            self.state.left_stick_x.abs() > 0.55 || self.state.left_stick_y.abs() > 0.55;
        let mut fire_stick_nav = false;
        if !stick_active {
            if self.state.left_stick_x.abs() < 0.32 && self.state.left_stick_y.abs() < 0.32 {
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

        let stick_nav_up = fire_stick_nav && self.state.left_stick_y > 0.55;
        let stick_nav_down = fire_stick_nav && self.state.left_stick_y < -0.55;
        let stick_nav_left = fire_stick_nav && self.state.left_stick_x < -0.55;
        let stick_nav_right = fire_stick_nav && self.state.left_stick_x > 0.55;

        let dpad_up_edge =
            (self.state.dpad_up || sub_frame_press.dpad_up) && !self.prev_state.dpad_up;
        let dpad_down_edge =
            (self.state.dpad_down || sub_frame_press.dpad_down) && !self.prev_state.dpad_down;
        let dpad_left_edge =
            (self.state.dpad_left || sub_frame_press.dpad_left) && !self.prev_state.dpad_left;
        let dpad_right_edge =
            (self.state.dpad_right || sub_frame_press.dpad_right) && !self.prev_state.dpad_right;

        GamepadEvents {
            south_just_pressed: (self.state.btn_south || sub_frame_press.btn_south)
                && !self.prev_state.btn_south,
            east_just_pressed: (self.state.btn_east || sub_frame_press.btn_east)
                && !self.prev_state.btn_east,
            west_just_pressed: (self.state.btn_west || sub_frame_press.btn_west)
                && !self.prev_state.btn_west,
            north_just_pressed: (self.state.btn_north || sub_frame_press.btn_north)
                && !self.prev_state.btn_north,
            lb_just_pressed: (self.state.btn_lb || sub_frame_press.btn_lb)
                && !self.prev_state.btn_lb,
            rb_just_pressed: (self.state.btn_rb || sub_frame_press.btn_rb)
                && !self.prev_state.btn_rb,
            l3_just_pressed: (self.state.btn_l3 || sub_frame_press.btn_l3)
                && !self.prev_state.btn_l3,
            r3_just_pressed: (self.state.btn_r3 || sub_frame_press.btn_r3)
                && !self.prev_state.btn_r3,
            start_just_pressed: (self.state.btn_start || sub_frame_press.btn_start)
                && !self.prev_state.btn_start,
            select_just_pressed: (self.state.btn_select || sub_frame_press.btn_select)
                && !self.prev_state.btn_select,
            dpad_up_just_pressed: dpad_up_edge,
            dpad_down_just_pressed: dpad_down_edge,
            dpad_left_just_pressed: dpad_left_edge,
            dpad_right_just_pressed: dpad_right_edge,
            menu_up: dpad_up_edge || stick_nav_up,
            menu_down: dpad_down_edge || stick_nav_down,
            menu_left: dpad_left_edge || stick_nav_left,
            menu_right: dpad_right_edge || stick_nav_right,
            right_trigger_just_pressed: ((self.state.btn_rt || sub_frame_press.btn_rt)
                && !self.prev_state.btn_rt)
                || (self.state.right_trigger > 0.15 && self.prev_state.right_trigger <= 0.15),
            left_trigger_just_pressed: ((self.state.btn_lt || sub_frame_press.btn_lt)
                && !self.prev_state.btn_lt)
                || (self.state.left_trigger > 0.15 && self.prev_state.left_trigger <= 0.15),
        }
    }
}
