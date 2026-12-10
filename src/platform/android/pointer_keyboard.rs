//! Physical mouse and hardware keyboard state tracking for Android tablets/devices.
//! Maps Android `KeyEvent`/`MotionEvent` inputs into desktop-equivalent `InputState` values with sub-frame latching.

#![allow(dead_code)]

use std::collections::HashSet;

use crate::core::controls::KeyCode;

use super::touch_types::TouchUiKind;

pub const MOUSE_EVENT_RELATIVE: i32 = 0;
pub const MOUSE_EVENT_ABSOLUTE: i32 = 1;
pub const MOUSE_EVENT_SCROLL: i32 = 2;
pub const MOUSE_EVENT_HOVER_EXIT: i32 = 3;

pub const MOUSE_BTN_LEFT: i32 = 1 << 0;
pub const MOUSE_BTN_RIGHT: i32 = 1 << 1;
pub const MOUSE_BTN_MIDDLE: i32 = 1 << 2;
pub const MOUSE_BTN_BACK: i32 = 1 << 3;
pub const MOUSE_BTN_FORWARD: i32 = 1 << 4;

#[derive(Default)]
pub struct AndroidMouseKeyboardState {
    pub mouse_connected: bool,
    pub keyboard_connected: bool,
    pub mouse_active: bool,
    pub keyboard_active: bool,
    pub pointer_captured: bool,

    pub cursor_pos: Option<(f32, f32)>,
    last_abs_view_pos: Option<(f32, f32)>,
    pub mouse_dx: f32,
    pub mouse_dy: f32,
    pub scroll_delta: f32,

    pub buttons_down: i32,
    pub buttons_pulse: i32,

    pub keys_down: HashSet<KeyCode>,
    pub keys_pulse: HashSet<KeyCode>,
}

impl AndroidMouseKeyboardState {
    pub fn set_connected_devices(&mut self, has_mouse: bool, has_keyboard: bool) {
        let was_keyboard_connected = self.keyboard_connected;
        self.mouse_connected = has_mouse;
        self.keyboard_connected = has_keyboard;
        if !has_mouse {
            self.mouse_active = false;
            self.pointer_captured = false;
            self.buttons_down = 0;
            self.last_abs_view_pos = None;
        }
        // DLACZEGO: Only release held keys when an OS-enumerated physical keyboard actually disconnects;
        // virtual/non-alphabetic keyboards (DeX, scrcpy, gaming keypads) report `has_keyboard = false`
        // during unrelated InputDevice updates and must not have active key state wiped.
        if was_keyboard_connected && !has_keyboard {
            self.keyboard_active = false;
            self.keys_down.clear();
        }
    }

    pub fn set_pointer_captured(&mut self, captured: bool) {
        self.pointer_captured = captured;
        self.last_abs_view_pos = None;
    }

    /// Resets transient buttons/deltas when switching back to touchscreen controls or pausing.
    pub fn on_touch_takeover(&mut self) {
        self.mouse_active = false;
        self.keyboard_active = false;
        self.mouse_dx = 0.0;
        self.mouse_dy = 0.0;
        self.scroll_delta = 0.0;
        self.buttons_down = 0;
        self.buttons_pulse = 0;
        self.last_abs_view_pos = None;
    }

    pub fn reset_all(&mut self) {
        self.on_touch_takeover();
        self.pointer_captured = false;
        self.keys_down.clear();
        self.keys_pulse.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_mouse_event(
        &mut self,
        event_type: i32,
        x_or_dx: f32,
        y_or_dy: f32,
        screen_w: f32,
        screen_h: f32,
        frame_w: f32,
        frame_h: f32,
        buttons_mask: i32,
        scroll_y: f32,
        ui_kind: TouchUiKind,
    ) {
        if event_type == MOUSE_EVENT_HOVER_EXIT {
            self.last_abs_view_pos = None;
            return;
        }

        self.mouse_active = true;
        self.mouse_connected = true;

        let newly_pressed = buttons_mask & !self.buttons_down;
        self.buttons_pulse |= newly_pressed;
        self.buttons_down = buttons_mask;

        match event_type {
            MOUSE_EVENT_RELATIVE => {
                // DLACZEGO: Android `onCapturedPointerEvent` delivers raw display-pixel deltas,
                // matching desktop `MouseCapture::poll_delta()` sensitivity directly.
                self.mouse_dx += x_or_dx;
                self.mouse_dy += y_or_dy;
                self.last_abs_view_pos = None;
            }
            MOUSE_EVENT_ABSOLUTE => {
                let norm_x = if screen_w > 0.0 {
                    ((x_or_dx / screen_w) * frame_w).clamp(0.0, frame_w)
                } else {
                    x_or_dx
                };
                let norm_y = if screen_h > 0.0 {
                    ((y_or_dy / screen_h) * frame_h).clamp(0.0, frame_h)
                } else {
                    y_or_dy
                };
                self.cursor_pos = Some((norm_x, norm_y));

                // Fallback relative look when in Playing state without OS pointer capture (Android < 8 or capture pending).
                if ui_kind.is_playing() && !self.pointer_captured {
                    if let Some((lx, ly)) = self.last_abs_view_pos {
                        self.mouse_dx += x_or_dx - lx;
                        self.mouse_dy += y_or_dy - ly;
                    }
                    self.last_abs_view_pos = Some((x_or_dx, y_or_dy));
                } else {
                    self.last_abs_view_pos = None;
                }
            }
            MOUSE_EVENT_SCROLL => {
                self.scroll_delta += scroll_y;
            }
            _ => {}
        }
    }

    pub fn handle_key_event(&mut self, android_key_code: i32, down: bool) -> Option<KeyCode> {
        let kc = map_android_keycode(android_key_code)?;
        self.keyboard_active = true;

        let apply = |set: &mut HashSet<KeyCode>, pulse: &mut HashSet<KeyCode>, code: KeyCode| {
            if down {
                set.insert(code);
                pulse.insert(code);
            } else {
                set.remove(&code);
            }
        };

        apply(&mut self.keys_down, &mut self.keys_pulse, kc);
        // Mirror side-specific modifiers to generic Shift/Ctrl/Alt just like desktop `input_map.rs`.
        match kc {
            KeyCode::LeftShift | KeyCode::RightShift => {
                if down {
                    self.keys_down.insert(KeyCode::Shift);
                    self.keys_pulse.insert(KeyCode::Shift);
                } else if !self.keys_down.contains(&KeyCode::LeftShift)
                    && !self.keys_down.contains(&KeyCode::RightShift)
                {
                    self.keys_down.remove(&KeyCode::Shift);
                }
            }
            KeyCode::LeftCtrl | KeyCode::RightCtrl => {
                if down {
                    self.keys_down.insert(KeyCode::Ctrl);
                    self.keys_pulse.insert(KeyCode::Ctrl);
                } else if !self.keys_down.contains(&KeyCode::LeftCtrl)
                    && !self.keys_down.contains(&KeyCode::RightCtrl)
                {
                    self.keys_down.remove(&KeyCode::Ctrl);
                }
            }
            KeyCode::LeftAlt | KeyCode::RightAlt => {
                if down {
                    self.keys_down.insert(KeyCode::Alt);
                    self.keys_pulse.insert(KeyCode::Alt);
                } else if !self.keys_down.contains(&KeyCode::LeftAlt)
                    && !self.keys_down.contains(&KeyCode::RightAlt)
                {
                    self.keys_down.remove(&KeyCode::Alt);
                }
            }
            _ => {}
        }
        Some(kc)
    }

    #[inline]
    pub fn is_key_active(&self, kc: KeyCode) -> bool {
        self.keys_down.contains(&kc) || self.keys_pulse.contains(&kc)
    }

    #[inline]
    pub fn is_mouse_btn_active(&self, mask: i32) -> bool {
        ((self.buttons_down | self.buttons_pulse) & mask) != 0
    }

    pub fn collect_keys_down(&self) -> HashSet<KeyCode> {
        let mut out = self.keys_down.clone();
        out.extend(self.keys_pulse.iter().copied());
        out
    }

    pub fn end_frame(&mut self) {
        self.mouse_dx = 0.0;
        self.mouse_dy = 0.0;
        self.scroll_delta = 0.0;
        self.buttons_pulse = 0;
        self.keys_pulse.clear();
    }
}

/// Maps Android `android.view.KeyEvent.KEYCODE_*` integers to platform-agnostic `KeyCode`.
pub fn map_android_keycode(key_code: i32) -> Option<KeyCode> {
    match key_code {
        7 => Some(KeyCode::Key0),
        8 => Some(KeyCode::Key1),
        9 => Some(KeyCode::Key2),
        10 => Some(KeyCode::Key3),
        11 => Some(KeyCode::Key4),
        12 => Some(KeyCode::Key5),
        13 => Some(KeyCode::Key6),
        14 => Some(KeyCode::Key7),
        15 => Some(KeyCode::Key8),
        16 => Some(KeyCode::Key9),
        19 => Some(KeyCode::Up),
        20 => Some(KeyCode::Down),
        21 => Some(KeyCode::Left),
        22 => Some(KeyCode::Right),
        29 => Some(KeyCode::A),
        30 => Some(KeyCode::B),
        31 => Some(KeyCode::C),
        32 => Some(KeyCode::D),
        33 => Some(KeyCode::E),
        34 => Some(KeyCode::F),
        35 => Some(KeyCode::G),
        36 => Some(KeyCode::H),
        37 => Some(KeyCode::I),
        38 => Some(KeyCode::J),
        39 => Some(KeyCode::K),
        40 => Some(KeyCode::L),
        41 => Some(KeyCode::M),
        42 => Some(KeyCode::N),
        43 => Some(KeyCode::O),
        44 => Some(KeyCode::P),
        45 => Some(KeyCode::Q),
        46 => Some(KeyCode::R),
        47 => Some(KeyCode::S),
        48 => Some(KeyCode::T),
        49 => Some(KeyCode::U),
        50 => Some(KeyCode::V),
        51 => Some(KeyCode::W),
        52 => Some(KeyCode::X),
        53 => Some(KeyCode::Y),
        54 => Some(KeyCode::Z),
        55 => Some(KeyCode::Comma),
        56 => Some(KeyCode::Period),
        57 => Some(KeyCode::LeftAlt),
        58 => Some(KeyCode::RightAlt),
        59 => Some(KeyCode::LeftShift),
        60 => Some(KeyCode::RightShift),
        61 => Some(KeyCode::Tab),
        62 => Some(KeyCode::Space),
        66 => Some(KeyCode::Enter),
        67 => Some(KeyCode::Backspace),
        68 => Some(KeyCode::Grave),
        69 => Some(KeyCode::Minus),
        70 => Some(KeyCode::Equal),
        71 => Some(KeyCode::LeftBracket),
        72 => Some(KeyCode::RightBracket),
        73 => Some(KeyCode::Backslash),
        74 => Some(KeyCode::Semicolon),
        75 => Some(KeyCode::Apostrophe),
        76 => Some(KeyCode::Slash),
        81 => Some(KeyCode::Equal),
        92 => Some(KeyCode::PageUp),
        93 => Some(KeyCode::PageDown),
        111 => Some(KeyCode::Escape),
        112 => Some(KeyCode::Delete),
        113 => Some(KeyCode::LeftCtrl),
        114 => Some(KeyCode::RightCtrl),
        115 => Some(KeyCode::CapsLock),
        116 => Some(KeyCode::ScrollLock),
        122 => Some(KeyCode::Home),
        123 => Some(KeyCode::End),
        124 => Some(KeyCode::Insert),
        131 => Some(KeyCode::F1),
        132 => Some(KeyCode::F2),
        133 => Some(KeyCode::F3),
        134 => Some(KeyCode::F4),
        135 => Some(KeyCode::F5),
        136 => Some(KeyCode::F6),
        137 => Some(KeyCode::F7),
        138 => Some(KeyCode::F8),
        139 => Some(KeyCode::F9),
        140 => Some(KeyCode::F10),
        141 => Some(KeyCode::F11),
        142 => Some(KeyCode::F12),
        143 => Some(KeyCode::NumLock),
        144 => Some(KeyCode::NumPad0),
        145 => Some(KeyCode::NumPad1),
        146 => Some(KeyCode::NumPad2),
        147 => Some(KeyCode::NumPad3),
        148 => Some(KeyCode::NumPad4),
        149 => Some(KeyCode::NumPad5),
        150 => Some(KeyCode::NumPad6),
        151 => Some(KeyCode::NumPad7),
        152 => Some(KeyCode::NumPad8),
        153 => Some(KeyCode::NumPad9),
        154 => Some(KeyCode::NumPadSlash),
        155 => Some(KeyCode::NumPadAsterisk),
        156 => Some(KeyCode::NumPadMinus),
        157 => Some(KeyCode::NumPadPlus),
        158 => Some(KeyCode::NumPadDot),
        160 => Some(KeyCode::NumPadEnter),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_mouse_relative_scroll_and_subframe_click_latch() {
        let mut st = AndroidMouseKeyboardState::default();
        st.set_pointer_captured(true);
        st.handle_mouse_event(
            MOUSE_EVENT_RELATIVE,
            12.5,
            -4.0,
            1920.0,
            1080.0,
            960.0,
            540.0,
            MOUSE_BTN_LEFT,
            0.0,
            TouchUiKind::Playing,
        );
        // Fast release within same frame must still register as clicked this frame.
        st.handle_mouse_event(
            MOUSE_EVENT_RELATIVE,
            3.5,
            1.0,
            1920.0,
            1080.0,
            960.0,
            540.0,
            0,
            0.0,
            TouchUiKind::Playing,
        );
        st.handle_mouse_event(
            MOUSE_EVENT_SCROLL,
            0.0,
            0.0,
            1920.0,
            1080.0,
            960.0,
            540.0,
            0,
            1.0,
            TouchUiKind::Playing,
        );
        assert!(st.mouse_active);
        assert!((st.mouse_dx - 16.0).abs() < 1e-4);
        assert!((st.mouse_dy - (-3.0)).abs() < 1e-4);
        assert!((st.scroll_delta - 1.0).abs() < 1e-4);
        assert!(st.is_mouse_btn_active(MOUSE_BTN_LEFT));

        st.end_frame();
        assert!(!st.is_mouse_btn_active(MOUSE_BTN_LEFT));
        assert_eq!(st.mouse_dx, 0.0);
        assert_eq!(st.scroll_delta, 0.0);
    }

    #[test]
    fn android_keyboard_maps_full_pc_keys_and_touch_takeover_clears_mouse() {
        let mut st = AndroidMouseKeyboardState::default();
        assert_eq!(st.handle_key_event(62, true), Some(KeyCode::Space));
        assert_eq!(st.handle_key_event(133, true), Some(KeyCode::F3));
        assert_eq!(st.handle_key_event(135, true), Some(KeyCode::F5));
        assert_eq!(st.handle_key_event(59, true), Some(KeyCode::LeftShift));
        assert!(st.is_key_active(KeyCode::Space));
        assert!(st.is_key_active(KeyCode::Shift));
        assert!(st.keyboard_active);

        st.on_touch_takeover();
        assert!(!st.mouse_active);
        assert!(!st.keyboard_active);
    }

    #[test]
    fn android_keyboard_wasd_modifiers_and_device_sync_preserve_virtual_keyboard() {
        let mut st = AndroidMouseKeyboardState::default();
        assert_eq!(st.handle_key_event(51, true), Some(KeyCode::W));
        assert_eq!(st.handle_key_event(59, true), Some(KeyCode::LeftShift));
        assert_eq!(st.handle_key_event(60, true), Some(KeyCode::RightShift));
        assert_eq!(st.handle_key_event(81, true), Some(KeyCode::Equal));

        // Unrelated InputDevice sync (no alphabetic physical keyboard enumerated) must not wipe active virtual keyboard keys.
        st.set_connected_devices(true, false);
        assert!(st.keyboard_active);
        assert!(st.is_key_active(KeyCode::W));
        assert!(st.is_key_active(KeyCode::Shift));

        // Releasing one Shift keeps generic Shift down until both are released.
        assert_eq!(st.handle_key_event(59, false), Some(KeyCode::LeftShift));
        st.end_frame();
        assert!(st.is_key_active(KeyCode::Shift));
        assert_eq!(st.handle_key_event(60, false), Some(KeyCode::RightShift));
        st.end_frame();
        assert!(!st.is_key_active(KeyCode::Shift));

        // Unplugging a physically enumerated keyboard clears held keys cleanly.
        st.set_connected_devices(true, true);
        assert_eq!(st.handle_key_event(51, true), Some(KeyCode::W));
        st.set_connected_devices(true, false);
        assert!(!st.keyboard_active);
        assert!(!st.keys_down.contains(&KeyCode::W));
    }
}
