//! Browser keyboard, mouse, and pointer-lock state translation into `InputState`.
//! Maps DOM `KeyboardEvent.code` strings and preserves modifier side state across key repeats.

use std::collections::HashSet;

use crate::app::{InputState, HEIGHT, WIDTH};
use crate::core::controls::KeyCode;

use super::gamepad::WebGamepadFrame;

/// Maps a DOM `KeyboardEvent.code` string to the engine's logical `KeyCode`.
pub fn map_dom_code(code: &str) -> Option<KeyCode> {
    match code {
        "KeyA" => Some(KeyCode::A),
        "KeyB" => Some(KeyCode::B),
        "KeyC" => Some(KeyCode::C),
        "KeyD" => Some(KeyCode::D),
        "KeyE" => Some(KeyCode::E),
        "KeyF" => Some(KeyCode::F),
        "KeyG" => Some(KeyCode::G),
        "KeyH" => Some(KeyCode::H),
        "KeyI" => Some(KeyCode::I),
        "KeyJ" => Some(KeyCode::J),
        "KeyK" => Some(KeyCode::K),
        "KeyL" => Some(KeyCode::L),
        "KeyM" => Some(KeyCode::M),
        "KeyN" => Some(KeyCode::N),
        "KeyO" => Some(KeyCode::O),
        "KeyP" => Some(KeyCode::P),
        "KeyQ" => Some(KeyCode::Q),
        "KeyR" => Some(KeyCode::R),
        "KeyS" => Some(KeyCode::S),
        "KeyT" => Some(KeyCode::T),
        "KeyU" => Some(KeyCode::U),
        "KeyV" => Some(KeyCode::V),
        "KeyW" => Some(KeyCode::W),
        "KeyX" => Some(KeyCode::X),
        "KeyY" => Some(KeyCode::Y),
        "KeyZ" => Some(KeyCode::Z),
        "Digit0" => Some(KeyCode::Key0),
        "Digit1" => Some(KeyCode::Key1),
        "Digit2" => Some(KeyCode::Key2),
        "Digit3" => Some(KeyCode::Key3),
        "Digit4" => Some(KeyCode::Key4),
        "Digit5" => Some(KeyCode::Key5),
        "Digit6" => Some(KeyCode::Key6),
        "Digit7" => Some(KeyCode::Key7),
        "Digit8" => Some(KeyCode::Key8),
        "Digit9" => Some(KeyCode::Key9),
        "F1" => Some(KeyCode::F1),
        "F2" => Some(KeyCode::F2),
        "F3" => Some(KeyCode::F3),
        "F4" => Some(KeyCode::F4),
        "F5" => Some(KeyCode::F5),
        "F6" => Some(KeyCode::F6),
        "F7" => Some(KeyCode::F7),
        "F8" => Some(KeyCode::F8),
        "F9" => Some(KeyCode::F9),
        "F10" => Some(KeyCode::F10),
        "F11" => Some(KeyCode::F11),
        "F12" => Some(KeyCode::F12),
        "F13" => Some(KeyCode::F13),
        "F14" => Some(KeyCode::F14),
        "F15" => Some(KeyCode::F15),
        "F16" => Some(KeyCode::F16),
        "F17" => Some(KeyCode::F17),
        "F18" => Some(KeyCode::F18),
        "F19" => Some(KeyCode::F19),
        "F20" => Some(KeyCode::F20),
        "F21" => Some(KeyCode::F21),
        "F22" => Some(KeyCode::F22),
        "F23" => Some(KeyCode::F23),
        "F24" => Some(KeyCode::F24),
        "Space" => Some(KeyCode::Space),
        "ShiftLeft" => Some(KeyCode::LeftShift),
        "ShiftRight" => Some(KeyCode::RightShift),
        "ControlLeft" => Some(KeyCode::LeftCtrl),
        "ControlRight" => Some(KeyCode::RightCtrl),
        "AltLeft" => Some(KeyCode::LeftAlt),
        "AltRight" => Some(KeyCode::RightAlt),
        "Escape" => Some(KeyCode::Escape),
        "Enter" => Some(KeyCode::Enter),
        "Backspace" => Some(KeyCode::Backspace),
        "Delete" => Some(KeyCode::Delete),
        "Tab" => Some(KeyCode::Tab),
        "Insert" => Some(KeyCode::Insert),
        "Home" => Some(KeyCode::Home),
        "End" => Some(KeyCode::End),
        "PageUp" => Some(KeyCode::PageUp),
        "PageDown" => Some(KeyCode::PageDown),
        "ArrowUp" => Some(KeyCode::Up),
        "ArrowDown" => Some(KeyCode::Down),
        "ArrowLeft" => Some(KeyCode::Left),
        "ArrowRight" => Some(KeyCode::Right),
        "CapsLock" => Some(KeyCode::CapsLock),
        "NumLock" => Some(KeyCode::NumLock),
        "ScrollLock" => Some(KeyCode::ScrollLock),
        "Minus" => Some(KeyCode::Minus),
        "Equal" => Some(KeyCode::Equal),
        "BracketLeft" => Some(KeyCode::LeftBracket),
        "BracketRight" => Some(KeyCode::RightBracket),
        "Semicolon" => Some(KeyCode::Semicolon),
        "Quote" => Some(KeyCode::Apostrophe),
        "Backquote" => Some(KeyCode::Grave),
        "Backslash" | "IntlBackslash" => Some(KeyCode::Backslash),
        "Slash" => Some(KeyCode::Slash),
        "Comma" => Some(KeyCode::Comma),
        "Period" => Some(KeyCode::Period),
        "Numpad0" => Some(KeyCode::NumPad0),
        "Numpad1" => Some(KeyCode::NumPad1),
        "Numpad2" => Some(KeyCode::NumPad2),
        "Numpad3" => Some(KeyCode::NumPad3),
        "Numpad4" => Some(KeyCode::NumPad4),
        "Numpad5" => Some(KeyCode::NumPad5),
        "Numpad6" => Some(KeyCode::NumPad6),
        "Numpad7" => Some(KeyCode::NumPad7),
        "Numpad8" => Some(KeyCode::NumPad8),
        "Numpad9" => Some(KeyCode::NumPad9),
        "NumpadDecimal" => Some(KeyCode::NumPadDot),
        "NumpadDivide" => Some(KeyCode::NumPadSlash),
        "NumpadMultiply" => Some(KeyCode::NumPadAsterisk),
        "NumpadSubtract" => Some(KeyCode::NumPadMinus),
        "NumpadAdd" => Some(KeyCode::NumPadPlus),
        "NumpadEnter" => Some(KeyCode::NumPadEnter),
        _ => None,
    }
}

/// Accumulated per-frame browser keyboard, mouse, and pointer-lock state.
#[derive(Debug, Default)]
pub struct WebInputState {
    pub keys_down: HashSet<KeyCode>,
    pub typed_chars: Vec<char>,
    pub mouse_pos: Option<(f32, f32)>,
    pub mouse_dx: f32,
    pub mouse_dy: f32,
    pub scroll_delta: f32,
    pub mouse_left: bool,
    pub mouse_right: bool,
    pub mouse_middle: bool,
    pub mouse_4: bool,
    pub mouse_5: bool,
    pub is_pointer_locked: bool,
}

impl WebInputState {
    pub fn on_key_event(
        &mut self,
        code: &str,
        key: &str,
        pressed: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
    ) {
        if let Some(kc) = map_dom_code(code) {
            if pressed {
                self.keys_down.insert(kc);
            } else {
                self.keys_down.remove(&kc);
            }
            self.sync_modifier_aggregates();
        }

        // Allow AltGr / Ctrl+Alt characters (e.g. Polish diacritics) while ignoring pure Ctrl/Meta shortcuts.
        let is_pure_ctrl = ctrl && !alt;
        if pressed && !meta && !is_pure_ctrl {
            let mut chars = key.chars();
            if let (Some(ch), None) = (chars.next(), chars.next()) {
                if !ch.is_control() {
                    self.typed_chars.push(ch);
                }
            }
        }
    }

    pub fn push_pasted_text(&mut self, text: &str) {
        for ch in text.chars() {
            if !ch.is_control() {
                self.typed_chars.push(ch);
            }
        }
    }

    fn sync_modifier_aggregates(&mut self) {
        let shift = self.keys_down.contains(&KeyCode::LeftShift)
            || self.keys_down.contains(&KeyCode::RightShift);
        let ctrl = self.keys_down.contains(&KeyCode::LeftCtrl)
            || self.keys_down.contains(&KeyCode::RightCtrl);
        let alt = self.keys_down.contains(&KeyCode::LeftAlt)
            || self.keys_down.contains(&KeyCode::RightAlt);

        set_key_flag(&mut self.keys_down, KeyCode::Shift, shift);
        set_key_flag(&mut self.keys_down, KeyCode::Ctrl, ctrl);
        set_key_flag(&mut self.keys_down, KeyCode::Alt, alt);
    }

    pub fn set_mouse_button(&mut self, button: i16, pressed: bool) {
        match button {
            0 => self.mouse_left = pressed,
            1 => self.mouse_middle = pressed,
            2 => self.mouse_right = pressed,
            3 => self.mouse_4 = pressed,
            4 => self.mouse_5 = pressed,
            _ => {}
        }
    }

    pub fn clear_inputs(&mut self) {
        self.keys_down.clear();
        self.typed_chars.clear();
        self.mouse_left = false;
        self.mouse_right = false;
        self.mouse_middle = false;
        self.mouse_4 = false;
        self.mouse_5 = false;
        self.mouse_dx = 0.0;
        self.mouse_dy = 0.0;
        self.scroll_delta = 0.0;
    }

    /// Snapshots all browser and gamepad inputs into an `InputState` and resets per-frame deltas.
    pub fn build_input_state(&mut self, gp: &WebGamepadFrame) -> InputState {
        let has = |kc: KeyCode| self.keys_down.contains(&kc);
        let typed_chars = std::mem::take(&mut self.typed_chars);
        let mouse_dx = self.mouse_dx;
        let mouse_dy = self.mouse_dy;
        let scroll_delta = self.scroll_delta;
        self.mouse_dx = 0.0;
        self.mouse_dy = 0.0;
        self.scroll_delta = 0.0;

        InputState {
            mouse_dx,
            mouse_dy,
            mouse_pos: self.mouse_pos,
            mouse_left: self.mouse_left,
            mouse_right: self.mouse_right,
            mouse_middle: self.mouse_middle,
            mouse_4: self.mouse_4,
            mouse_5: self.mouse_5,
            mouse_extra: [false; 4],
            scroll_delta,
            window_size: Some((WIDTH, HEIGHT)),
            keys_down: self.keys_down.clone(),

            key_w: has(KeyCode::W),
            key_s: has(KeyCode::S),
            key_a: has(KeyCode::A),
            key_d: has(KeyCode::D),
            key_space: has(KeyCode::Space),
            key_shift: has(KeyCode::Shift),
            key_ctrl: has(KeyCode::Ctrl),
            key_c: has(KeyCode::C),
            key_v: has(KeyCode::V),
            key_x: has(KeyCode::X),
            key_escape: has(KeyCode::Escape),
            key_p: has(KeyCode::P),
            key_f: has(KeyCode::F),
            key_e: has(KeyCode::E),
            key_q: has(KeyCode::Q),
            key_g: has(KeyCode::G),
            key_m: has(KeyCode::M),
            key_f3: has(KeyCode::F3),
            key_f5: has(KeyCode::F5),
            key_enter: has(KeyCode::Enter) || has(KeyCode::NumPadEnter),
            key_up: has(KeyCode::Up),
            key_down: has(KeyCode::Down),
            key_left: has(KeyCode::Left),
            key_right: has(KeyCode::Right),
            key_n: has(KeyCode::N),
            key_b: has(KeyCode::B),
            key_u: has(KeyCode::U),
            key_del: has(KeyCode::Delete),
            key_backspace: has(KeyCode::Backspace),
            key_tab: has(KeyCode::Tab),
            key_t: has(KeyCode::T),
            key_slash: has(KeyCode::Slash) || has(KeyCode::NumPadSlash),
            // DLACZEGO: Hotbar slot 0..9 maps Digit1..Digit9 then Digit0, matching desktop `input_map.rs`.
            key_digits: [
                has(KeyCode::Key1),
                has(KeyCode::Key2),
                has(KeyCode::Key3),
                has(KeyCode::Key4),
                has(KeyCode::Key5),
                has(KeyCode::Key6),
                has(KeyCode::Key7),
                has(KeyCode::Key8),
                has(KeyCode::Key9),
                has(KeyCode::Key0),
            ],
            typed_chars,

            gp_left_stick_x: gp.left_stick_x,
            gp_left_stick_y: gp.left_stick_y,
            gp_right_stick_x: gp.right_stick_x,
            gp_right_stick_y: gp.right_stick_y,
            gp_left_trigger: gp.left_trigger,
            gp_right_trigger: gp.right_trigger,
            gp_btn_south: gp.btn_south,
            gp_btn_east: gp.btn_east,
            gp_btn_west: gp.btn_west,
            gp_btn_north: gp.btn_north,
            gp_btn_lb: gp.btn_lb,
            gp_btn_rb: gp.btn_rb,
            gp_btn_l3: gp.btn_l3,
            gp_btn_r3: gp.btn_r3,
            gp_btn_start: gp.btn_start,
            gp_btn_select: gp.btn_select,
            gp_dpad_up: gp.dpad_up,
            gp_dpad_down: gp.dpad_down,
            gp_dpad_left: gp.dpad_left,
            gp_dpad_right: gp.dpad_right,

            gp_south_just_pressed: gp.south_just_pressed,
            gp_east_just_pressed: gp.east_just_pressed,
            gp_west_just_pressed: gp.west_just_pressed,
            gp_north_just_pressed: gp.north_just_pressed,
            gp_lb_just_pressed: gp.lb_just_pressed,
            gp_rb_just_pressed: gp.rb_just_pressed,
            gp_l3_just_pressed: gp.l3_just_pressed,
            gp_r3_just_pressed: gp.r3_just_pressed,
            gp_start_just_pressed: gp.start_just_pressed,
            gp_select_just_pressed: gp.select_just_pressed,
            gp_dpad_up_just_pressed: gp.dpad_up_just_pressed,
            gp_dpad_down_just_pressed: gp.dpad_down_just_pressed,
            gp_dpad_left_just_pressed: gp.dpad_left_just_pressed,
            gp_dpad_right_just_pressed: gp.dpad_right_just_pressed,
            gp_menu_up: gp.menu_up,
            gp_menu_down: gp.menu_down,
            gp_menu_left: gp.menu_left,
            gp_menu_right: gp.menu_right,
            gp_right_trigger_just_pressed: gp.right_trigger_just_pressed,
            gp_left_trigger_just_pressed: gp.left_trigger_just_pressed,

            is_mouse_captured: self.is_pointer_locked,
            gp_connected: gp.connected,
        }
    }
}

#[inline]
fn set_key_flag(set: &mut HashSet<KeyCode>, key: KeyCode, active: bool) {
    if active {
        set.insert(key);
    } else {
        set.remove(&key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_dom_codes_and_preserves_dual_shift_modifier() {
        let mut input = WebInputState::default();
        input.on_key_event("ShiftLeft", "Shift", true, false, false, false);
        input.on_key_event("ShiftRight", "Shift", true, false, false, false);
        assert!(input.keys_down.contains(&KeyCode::Shift));

        input.on_key_event("ShiftLeft", "Shift", false, false, false, false);
        assert!(input.keys_down.contains(&KeyCode::Shift));

        input.on_key_event("ShiftRight", "Shift", false, false, false, false);
        assert!(!input.keys_down.contains(&KeyCode::Shift));
    }

    #[test]
    fn accepts_polish_altgr_chars_and_filters_pure_ctrl_shortcuts() {
        let mut input = WebInputState::default();
        input.on_key_event("KeyC", "c", true, true, false, false);
        assert!(input.typed_chars.is_empty());

        input.on_key_event("KeyA", "ą", true, true, true, false);
        input.on_key_event("KeyL", "ł", true, false, true, false);
        assert_eq!(input.typed_chars, vec!['ą', 'ł']);
    }

    #[test]
    fn maps_digits_for_hotbar_and_clears_inputs_on_blur() {
        let mut input = WebInputState::default();
        input.on_key_event("Digit1", "1", true, false, false, false);
        input.on_key_event("Digit0", "0", true, false, false, false);
        input.on_key_event("F11", "F11", true, false, false, false);
        input.set_mouse_button(1, true);
        input.add_mouse_delta_for_test(12.0, -4.0);

        let snap = input.build_input_state(&WebGamepadFrame::default());
        assert!(snap.key_digits[0]);
        assert!(snap.key_digits[9]);
        assert!(snap.is_key_down(KeyCode::F11));
        assert!(snap.mouse_middle);
        assert_eq!(snap.mouse_dx, 12.0);
        assert_eq!(snap.mouse_dy, -4.0);

        input.clear_inputs();
        let cleared = input.build_input_state(&WebGamepadFrame::default());
        assert!(cleared.keys_down.is_empty());
        assert!(!cleared.mouse_middle);
        assert!(!cleared.key_digits[0]);
    }

    impl WebInputState {
        fn add_mouse_delta_for_test(&mut self, dx: f32, dy: f32) {
            self.mouse_dx += dx;
            self.mouse_dy += dy;
        }
    }
}
