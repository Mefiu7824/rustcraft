//! Android multi-touch state tracker, analog joystick math, and raw pointer event dispatcher.
//! Delegates hit-testing to `touch_layout` and UI pinch/scroll state updates to `touch_gestures`.

#![allow(dead_code)]

use std::collections::HashMap;

use super::touch_types::{
    MenuTouchMode, TouchRole, TouchUiKind, AMOTION_EVENT_ACTION_CANCEL, AMOTION_EVENT_ACTION_DOWN,
    AMOTION_EVENT_ACTION_MOVE, AMOTION_EVENT_ACTION_POINTER_DOWN, AMOTION_EVENT_ACTION_POINTER_UP,
    AMOTION_EVENT_ACTION_UP, BUTTON_LOOK_DEADZONE, CAMERA_DRAG_DEADZONE, HOLD_MINE_DELAY_SECS,
    WORLDMAP_LONG_PRESS_SECS,
};

#[derive(Default)]
pub struct TouchTracker {
    pub(super) touches: HashMap<i32, (f32, f32)>,
    pub(super) roles: HashMap<i32, TouchRole>,
    pub mouse_dx: f32,
    pub mouse_dy: f32,
    pub scroll_delta: f32,
    pub(super) prev_pinch_dist: Option<f32>,

    // UI pointer & sub-frame click latching so <16ms taps are never dropped between frames
    pub ui_touch_pos: Option<(f32, f32)>,
    pub ui_pointer_down: bool,
    pub ui_click_latch_frames: u8,
    pub ui_right_click_pulse: bool,
    pub menu_mode: MenuTouchMode,
    pub pending_container_drop: Option<(f32, f32, bool)>,

    // Gameplay button states & frame-latched pulses
    pub btn_jump: bool,
    pub btn_jump_pulse: bool,
    pub btn_sneak_held: bool,
    pub sneak_latched: bool,
    pub btn_sprint: bool,
    pub btn_mine: bool,
    pub btn_mine_pulse: bool,
    pub btn_place_held: bool,
    pub btn_place_pulse: bool,
    pub tap_world_pulse: bool,
    pub offhand_swap_just: bool,
    pub btn_drop_just: bool,
    pub btn_menu_just: bool,
    pub btn_inv_just: bool,
    pub btn_chat_just: bool,
    pub btn_slash_just: bool,
    pub btn_quest_just: bool,
    pub btn_map_just: bool,
    pub btn_minimap_mode_just: bool,
    pub btn_fly_just: bool,
    pub btn_cam_just: bool,
    pub btn_tab_just: bool,
    pub btn_up_just: bool,
    pub btn_down_just: bool,
    pub selected_hotbar: Option<u8>,
    pub pending_haptic_tick: bool,

    // Physical keyboard states
    pub key_jump: bool,
    pub key_sneak: bool,
    pub key_mine: bool,
    pub key_place_held: bool,
    pub key_move_forward: bool,
    pub key_move_backward: bool,
    pub key_move_left: bool,
    pub key_move_right: bool,
    pub key_arrow_up: bool,
    pub key_arrow_down: bool,
    pub key_arrow_left: bool,
    pub key_arrow_right: bool,
    pub hardware_keys_down: std::collections::HashSet<crate::core::controls::KeyCode>,

    // Virtual analog joystick state
    pub joystick_origin: Option<(f32, f32)>,
    pub stick_x: f32,
    pub stick_y: f32,
    pub stick_sprinting: bool,

    // Queued text input & keys from Android IME / hardware keyboard
    pub pending_typed_chars: Vec<char>,
    pub key_backspace_just: bool,
    pub key_enter_just: bool,
}

impl TouchTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates continuous hold timers (hold-to-mine, WorldMap long-press) and syncs button states.
    pub fn update_step(&mut self, ui_kind: TouchUiKind, fly_mode: bool) {
        if ui_kind.is_playing() {
            self.ui_touch_pos = None;
            self.ui_pointer_down = false;
            self.ui_click_latch_frames = 0;
            self.pending_container_drop = None;
            if self.menu_mode != MenuTouchMode::Normal {
                self.menu_mode = MenuTouchMode::Normal;
            }
        }
        if fly_mode {
            self.sneak_latched = false;
        }

        let mut triggered_haptic = false;
        for role in self.roles.values_mut() {
            match role {
                TouchRole::CameraLook {
                    start_time,
                    is_dragging: false,
                    is_mining_hold,
                    ..
                } if !*is_mining_hold
                    && start_time.elapsed().as_secs_f32() >= HOLD_MINE_DELAY_SECS =>
                {
                    *is_mining_hold = true;
                    triggered_haptic = true;
                }
                TouchRole::UiPointer {
                    start_time,
                    dragged: false,
                    long_press_fired,
                    ..
                } if ui_kind == TouchUiKind::WorldMap
                    && !*long_press_fired
                    && start_time.elapsed().as_secs_f32() >= WORLDMAP_LONG_PRESS_SECS =>
                {
                    *long_press_fired = true;
                    self.ui_right_click_pulse = true;
                    triggered_haptic = true;
                }
                _ => {}
            }
        }
        if triggered_haptic {
            self.pending_haptic_tick = true;
        }
        self.refresh_held_buttons();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_touch_event(
        &mut self,
        action: i32,
        pointer_id: i32,
        x: f32,
        y: f32,
        screen_w: f32,
        screen_h: f32,
        frame_w: f32,
        frame_h: f32,
        ui_kind: TouchUiKind,
        fly_mode: bool,
    ) {
        let norm_x = if screen_w > 0.0 {
            ((x / screen_w) * frame_w).clamp(0.0, frame_w)
        } else {
            x
        };
        let norm_y = if screen_h > 0.0 {
            ((y / screen_h) * frame_h).clamp(0.0, frame_h)
        } else {
            y
        };

        match action & 0xFF {
            AMOTION_EVENT_ACTION_DOWN | AMOTION_EVENT_ACTION_POINTER_DOWN => {
                self.touches.insert(pointer_id, (norm_x, norm_y));
                self.prev_pinch_dist = self.current_ui_pinch_distance();

                if !ui_kind.is_playing() {
                    let role =
                        self.classify_menu_touch_down(norm_x, norm_y, frame_w, frame_h, ui_kind);
                    if matches!(role, TouchRole::UiPointer { .. }) {
                        self.ui_touch_pos = Some((norm_x, norm_y));
                        self.ui_pointer_down = true;
                        self.ui_click_latch_frames = 1;
                        self.pending_container_drop = None;
                    } else {
                        self.pending_haptic_tick = true;
                    }
                    self.apply_role_press(role, fly_mode);
                    self.roles.insert(pointer_id, role);
                    return;
                }

                let role = self.classify_touch_down(norm_x, norm_y, frame_w, frame_h);
                if let TouchRole::MovementJoystick { origin_x, origin_y } = role {
                    self.joystick_origin = Some((origin_x, origin_y));
                    self.update_joystick(norm_x - origin_x, norm_y - origin_y);
                } else if !matches!(role, TouchRole::CameraLook { .. }) {
                    self.pending_haptic_tick = true;
                }
                self.apply_role_press(role, fly_mode);
                self.roles.insert(pointer_id, role);
            }
            AMOTION_EVENT_ACTION_MOVE => {
                if !self.roles.contains_key(&pointer_id) {
                    return;
                }
                self.touches.insert(pointer_id, (norm_x, norm_y));
                if !ui_kind.is_playing() {
                    self.handle_ui_move(pointer_id, norm_x, norm_y, ui_kind);
                    return;
                }
                self.handle_playing_move(pointer_id, norm_x, norm_y);
            }
            AMOTION_EVENT_ACTION_CANCEL => {
                self.cancel_touches();
            }
            AMOTION_EVENT_ACTION_UP | AMOTION_EVENT_ACTION_POINTER_UP => {
                self.touches.remove(&pointer_id);
                self.prev_pinch_dist = self.current_ui_pinch_distance();

                if let Some(role) = self.roles.remove(&pointer_id) {
                    match role {
                        TouchRole::CameraLook {
                            start_time,
                            is_dragging,
                            is_mining_hold,
                            ..
                        } => {
                            if !is_dragging
                                && !is_mining_hold
                                && start_time.elapsed().as_secs_f32() < HOLD_MINE_DELAY_SECS
                            {
                                self.tap_world_pulse = true;
                            }
                        }
                        TouchRole::UiPointer {
                            start_x, start_y, ..
                        } => {
                            self.ui_touch_pos = Some((norm_x, norm_y));
                            if ui_kind == TouchUiKind::Container
                                && self.menu_mode == MenuTouchMode::Normal
                                && (norm_x - start_x).hypot(norm_y - start_y) > 18.0
                            {
                                self.pending_container_drop = Some((norm_x, norm_y, false));
                            }
                        }
                        _ => {}
                    }
                }

                self.ui_pointer_down = self
                    .roles
                    .values()
                    .any(|r| matches!(r, TouchRole::UiPointer { .. }));
                if let Some((&pid, _)) = self
                    .roles
                    .iter()
                    .find(|(_, r)| matches!(r, TouchRole::UiPointer { .. }))
                {
                    if let Some(&pos) = self.touches.get(&pid) {
                        self.ui_touch_pos = Some(pos);
                    }
                }
                self.refresh_held_buttons();
                self.refresh_joystick();
            }
            _ => {}
        }
    }

    fn handle_playing_move(&mut self, pointer_id: i32, norm_x: f32, norm_y: f32) {
        let mut cam_delta: Option<(f32, f32)> = None;
        let mut joy_delta: Option<(f32, f32)> = None;

        if let Some(role) = self.roles.get_mut(&pointer_id) {
            match role {
                TouchRole::MovementJoystick { origin_x, origin_y } => {
                    joy_delta = Some((norm_x - *origin_x, norm_y - *origin_y));
                }
                TouchRole::CameraLook {
                    start_x,
                    start_y,
                    last_x,
                    last_y,
                    is_dragging,
                    is_mining_hold,
                    ..
                } => {
                    let dist = (norm_x - *start_x).hypot(norm_y - *start_y);
                    // DLACZEGO: Suppress micro-wobble before drag threshold so taps and hold-to-mine keep crosshair steady;
                    // once hold-to-mine engages (`is_mining_hold`), allow smooth camera aiming without cancelling mining.
                    if !*is_dragging && !*is_mining_hold {
                        if dist > CAMERA_DRAG_DEADZONE {
                            *is_dragging = true;
                            *last_x = norm_x;
                            *last_y = norm_y;
                        }
                    } else {
                        let (dx, dy) = (norm_x - *last_x, norm_y - *last_y);
                        *last_x = norm_x;
                        *last_y = norm_y;
                        cam_delta = Some((dx, dy));
                    }
                }
                TouchRole::JumpButton(anchor)
                | TouchRole::MineButton(anchor)
                | TouchRole::PlaceButton(anchor) => {
                    if !anchor.engaged {
                        if (norm_x - anchor.start_x).hypot(norm_y - anchor.start_y)
                            > BUTTON_LOOK_DEADZONE
                        {
                            anchor.engaged = true;
                            anchor.last_x = norm_x;
                            anchor.last_y = norm_y;
                        }
                    } else {
                        let (dx, dy) = (norm_x - anchor.last_x, norm_y - anchor.last_y);
                        anchor.last_x = norm_x;
                        anchor.last_y = norm_y;
                        cam_delta = Some((dx, dy));
                    }
                }
                _ => {}
            }
        }

        if let Some((dx, dy)) = joy_delta {
            self.update_joystick(dx, dy);
        }
        if let Some((dx, dy)) = cam_delta {
            self.apply_camera_delta(dx, dy);
        }
    }

    pub(super) fn apply_camera_delta(&mut self, dx: f32, dy: f32) {
        let step = dx.hypot(dy);
        if step <= 0.0001 {
            return;
        }
        // DLACZEGO: Mild velocity curve keeps slow aiming 1:1 precise while letting quick thumb flicks turn 180 deg comfortably.
        let gain = 2.15 * (1.0 + (step / 20.0).min(0.80));
        self.mouse_dx += dx * gain;
        self.mouse_dy += dy * gain;
    }

    pub(super) fn update_joystick(&mut self, dx: f32, dy: f32) {
        let deadzone = 7.0;
        let max_dist = 48.0;
        let dist = dx.hypot(dy);
        if dist > deadzone {
            let mag = ((dist - deadzone) / (max_dist - deadzone)).clamp(0.0, 1.0);
            self.stick_x = (dx / dist) * mag;
            self.stick_y = (dy / dist) * mag;
            self.stick_sprinting = mag > 0.88 && self.stick_y < -0.72;
        } else {
            self.stick_x = 0.0;
            self.stick_y = 0.0;
            self.stick_sprinting = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_roles_remain_isolated_when_fingers_cross_controls() {
        let mut tracker = TouchTracker::new();
        let (width, height) = (960.0, 540.0);

        tracker.handle_touch_event(
            AMOTION_EVENT_ACTION_DOWN,
            3,
            112.0,
            432.0,
            width,
            height,
            width,
            height,
            TouchUiKind::Playing,
            false,
        );
        tracker.handle_touch_event(
            AMOTION_EVENT_ACTION_POINTER_DOWN,
            7,
            892.0,
            408.0,
            width,
            height,
            width,
            height,
            TouchUiKind::Playing,
            false,
        );
        assert!(tracker.btn_jump);

        tracker.handle_touch_event(
            AMOTION_EVENT_ACTION_MOVE,
            3,
            892.0,
            408.0,
            width,
            height,
            width,
            height,
            TouchUiKind::Playing,
            false,
        );
        tracker.handle_touch_event(
            AMOTION_EVENT_ACTION_POINTER_UP,
            3,
            892.0,
            408.0,
            width,
            height,
            width,
            height,
            TouchUiKind::Playing,
            false,
        );
        assert!(tracker.btn_jump);

        tracker.handle_touch_event(
            AMOTION_EVENT_ACTION_UP,
            7,
            892.0,
            408.0,
            width,
            height,
            width,
            height,
            TouchUiKind::Playing,
            false,
        );
        assert!(!tracker.btn_jump);
        assert!(tracker.roles.is_empty());
    }

    #[test]
    fn move_from_unknown_pointer_does_not_create_touch_state() {
        let mut tracker = TouchTracker::new();
        tracker.handle_touch_event(
            AMOTION_EVENT_ACTION_MOVE,
            12,
            20.0,
            30.0,
            960.0,
            540.0,
            960.0,
            540.0,
            TouchUiKind::Playing,
            false,
        );
        assert!(tracker.touches.is_empty());
        assert!(tracker.roles.is_empty());
    }
}
