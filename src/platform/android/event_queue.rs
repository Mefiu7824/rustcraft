//! Lock-free atomics and short-locked UI-to-render input event queue for Android JNI.
//! Prevents Android UI/input callbacks from blocking on `GAME_INSTANCE` while a frame renders (ANR fix).

#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;

use crate::core::controls::KeyCode;

use super::input_bridge::classify_app_ui_kind;
use super::lifecycle::AndroidGameContext;

const BACKEND_UNKNOWN: u8 = 0;
const BACKEND_VULKAN: u8 = 1;
const BACKEND_OPENGL: u8 = 2;
const BACKEND_SOFTWARE: u8 = 3;

static SOFT_KEYBOARD_VISIBLE: AtomicBool = AtomicBool::new(false);
static CACHED_HW_ACCEL: AtomicBool = AtomicBool::new(false);
static CACHED_BACKEND_TAG: AtomicU8 = AtomicU8::new(BACKEND_UNKNOWN);

#[derive(Clone, Debug)]
pub(super) enum PendingUiEvent {
    Touch {
        action: i32,
        pointer_id: i32,
        x: f32,
        y: f32,
        screen_w: f32,
        screen_h: f32,
    },
    PhysicalInput,
    KeyboardDismissed,
    GamepadConnected(bool),
    GamepadKey {
        key_code: i32,
        down: bool,
    },
    Axis {
        axis_x: f32,
        axis_y: f32,
        axis_z: f32,
        axis_rz: f32,
        axis_lt: f32,
        axis_rt: f32,
        axis_hat_x: f32,
        axis_hat_y: f32,
    },
    TextInput(String),
    Key {
        key_code: i32,
        down: bool,
    },
}

#[derive(Default)]
pub(super) struct AndroidPendingEvents {
    events: Vec<PendingUiEvent>,
}

static PENDING_EVENTS: Mutex<AndroidPendingEvents> = Mutex::new(AndroidPendingEvents {
    events: Vec::new(),
});

pub(super) fn push_ui_event(event: PendingUiEvent) {
    if let Ok(mut queue) = PENDING_EVENTS.lock() {
        // Bound queue growth if the render thread is paused in background.
        if queue.events.len() < 1024 {
            queue.events.push(event);
        }
    }
}

pub(super) fn clear_pending_events() {
    if let Ok(mut queue) = PENDING_EVENTS.lock() {
        queue.events.clear();
    }
}

pub(super) fn set_cached_soft_keyboard(visible: bool) {
    SOFT_KEYBOARD_VISIBLE.store(visible, Ordering::Release);
}

pub(super) fn is_cached_soft_keyboard_visible() -> bool {
    SOFT_KEYBOARD_VISIBLE.load(Ordering::Acquire)
}

pub(super) fn set_cached_backend(backend_name: &str) {
    let (tag, hw) = match backend_name {
        "vulkan" => (BACKEND_VULKAN, true),
        "opengl" => (BACKEND_OPENGL, true),
        s if s.starts_with("gl") => (BACKEND_OPENGL, true),
        _ => (BACKEND_SOFTWARE, false),
    };
    CACHED_BACKEND_TAG.store(tag, Ordering::Release);
    CACHED_HW_ACCEL.store(hw, Ordering::Release);
}

pub(super) fn cached_backend_name() -> &'static str {
    match CACHED_BACKEND_TAG.load(Ordering::Acquire) {
        BACKEND_VULKAN => "vulkan",
        BACKEND_OPENGL => "opengl",
        BACKEND_SOFTWARE => "software",
        _ => "unknown",
    }
}

pub(super) fn cached_is_hardware_accelerated() -> bool {
    CACHED_HW_ACCEL.load(Ordering::Acquire)
}

pub(super) fn drain_pending_events(ctx: &mut AndroidGameContext) {
    let drained = {
        let Ok(mut queue) = PENDING_EVENTS.lock() else {
            return;
        };
        if queue.events.is_empty() {
            return;
        }
        std::mem::take(&mut queue.events)
    };

    for event in drained {
        apply_ui_event(ctx, event);
    }
}

fn apply_ui_event(ctx: &mut AndroidGameContext, event: PendingUiEvent) {
    match event {
        PendingUiEvent::Touch {
            action,
            pointer_id,
            x,
            y,
            screen_w,
            screen_h,
        } => {
            ctx.touch_used_this_frame = true;
            ctx.app.is_gamepad_active = false;
            ctx.physical_input_active = false;
            let ui_kind = classify_app_ui_kind(&ctx.app);
            let fly_mode = ctx.app.fly_mode;
            ctx.touch_tracker.handle_touch_event(
                action,
                pointer_id,
                x,
                y,
                screen_w,
                screen_h,
                ctx.width as f32,
                ctx.height as f32,
                ui_kind,
                fly_mode,
            );
        }
        PendingUiEvent::PhysicalInput => {
            ctx.physical_input_active = true;
        }
        PendingUiEvent::KeyboardDismissed => {
            ctx.soft_keyboard_visible = false;
            set_cached_soft_keyboard(false);
            ctx.app.cancel_ime();
            if ctx.app.chat.is_open {
                ctx.app.chat.close();
            }
            ctx.app.creative_search_focused = false;
        }
        PendingUiEvent::GamepadConnected(connected) => {
            ctx.gamepad.set_connected(connected);
        }
        PendingUiEvent::GamepadKey { key_code, down } => {
            ctx.gamepad.handle_key_event(key_code, down);
        }
        PendingUiEvent::Axis {
            axis_x,
            axis_y,
            axis_z,
            axis_rz,
            axis_lt,
            axis_rt,
            axis_hat_x,
            axis_hat_y,
        } => {
            ctx.gamepad.handle_axis_event(
                axis_x, axis_y, axis_z, axis_rz, axis_lt, axis_rt, axis_hat_x, axis_hat_y,
            );
        }
        PendingUiEvent::TextInput(text) => {
            for ch in text.chars() {
                ctx.touch_tracker.pending_typed_chars.push(ch);
            }
        }
        PendingUiEvent::Key { key_code, down } => {
            apply_android_key_event(ctx, key_code, down);
        }
    }
}

fn apply_android_key_event(ctx: &mut AndroidGameContext, key_code: i32, down: bool) {
    const KEYCODE_0: i32 = 7;
    const KEYCODE_9: i32 = 16;
    const KEYCODE_DPAD_UP: i32 = 19;
    const KEYCODE_DPAD_DOWN: i32 = 20;
    const KEYCODE_DPAD_LEFT: i32 = 21;
    const KEYCODE_DPAD_RIGHT: i32 = 22;
    const KEYCODE_A: i32 = 29;
    const KEYCODE_D: i32 = 32;
    const KEYCODE_E: i32 = 33;
    const KEYCODE_F: i32 = 34;
    const KEYCODE_G: i32 = 35;
    const KEYCODE_J: i32 = 38;
    const KEYCODE_M: i32 = 41;
    const KEYCODE_N: i32 = 42;
    const KEYCODE_Q: i32 = 45;
    const KEYCODE_S: i32 = 47;
    const KEYCODE_T: i32 = 48;
    const KEYCODE_W: i32 = 51;
    const KEYCODE_SHIFT_LEFT: i32 = 59;
    const KEYCODE_SHIFT_RIGHT: i32 = 60;
    const KEYCODE_TAB: i32 = 61;
    const KEYCODE_SPACE: i32 = 62;
    const KEYCODE_ENTER: i32 = 66;
    const KEYCODE_DEL: i32 = 67;
    const KEYCODE_SLASH: i32 = 76;
    const KEYCODE_ESCAPE: i32 = 111;
    const KEYCODE_FORWARD_DEL: i32 = 112;
    const KEYCODE_CTRL_LEFT: i32 = 113;
    const KEYCODE_CTRL_RIGHT: i32 = 114;
    const KEYCODE_NUMPAD_ENTER: i32 = 160;

    // Backwards-compatible fallback for gamepad button codes (`96..=110`) routed via `nativeKeyEvent`.
    if (96..=110).contains(&key_code) && ctx.gamepad.handle_key_event(key_code, down) {
        return;
    }
    if down && !ctx.soft_keyboard_visible {
        ctx.physical_input_active = true;
    }

    let mut set_hw = |kc: KeyCode| {
        if down {
            ctx.touch_tracker.hardware_keys_down.insert(kc);
        } else {
            ctx.touch_tracker.hardware_keys_down.remove(&kc);
        }
    };
    macro_rules! pulse_hw {
        ($pulse:ident, $kc:ident) => {{
            if down {
                ctx.touch_tracker.$pulse = true;
            }
            set_hw(KeyCode::$kc);
        }};
    }

    match key_code {
        KEYCODE_W => { ctx.touch_tracker.key_move_forward = down; set_hw(KeyCode::W); }
        KEYCODE_S => { ctx.touch_tracker.key_move_backward = down; set_hw(KeyCode::S); }
        KEYCODE_A => { ctx.touch_tracker.key_move_left = down; set_hw(KeyCode::A); }
        KEYCODE_D => { ctx.touch_tracker.key_move_right = down; set_hw(KeyCode::D); }
        KEYCODE_DPAD_UP => {
            ctx.touch_tracker.key_arrow_up = down;
            pulse_hw!(btn_up_just, Up);
        }
        KEYCODE_DPAD_DOWN => {
            ctx.touch_tracker.key_arrow_down = down;
            pulse_hw!(btn_down_just, Down);
        }
        KEYCODE_DPAD_LEFT => { ctx.touch_tracker.key_arrow_left = down; set_hw(KeyCode::Left); }
        KEYCODE_DPAD_RIGHT => { ctx.touch_tracker.key_arrow_right = down; set_hw(KeyCode::Right); }
        KEYCODE_SPACE => { ctx.touch_tracker.key_jump = down; set_hw(KeyCode::Space); }
        KEYCODE_SHIFT_LEFT | KEYCODE_SHIFT_RIGHT => { ctx.touch_tracker.key_sneak = down; set_hw(KeyCode::Shift); }
        KEYCODE_CTRL_LEFT | KEYCODE_CTRL_RIGHT => { ctx.touch_tracker.btn_sprint = down; set_hw(KeyCode::Ctrl); }
        KEYCODE_TAB => pulse_hw!(btn_tab_just, Tab),
        KEYCODE_ENTER | KEYCODE_NUMPAD_ENTER => pulse_hw!(key_enter_just, Enter),
        KEYCODE_DEL | KEYCODE_FORWARD_DEL => pulse_hw!(key_backspace_just, Backspace),
        KEYCODE_ESCAPE => pulse_hw!(btn_menu_just, Escape),
        KEYCODE_E => pulse_hw!(btn_inv_just, E),
        KEYCODE_F => pulse_hw!(offhand_swap_just, F),
        KEYCODE_Q => pulse_hw!(btn_drop_just, Q),
        KEYCODE_M => pulse_hw!(btn_map_just, M),
        KEYCODE_N => pulse_hw!(btn_minimap_mode_just, N),
        KEYCODE_J => pulse_hw!(btn_quest_just, J),
        KEYCODE_G => pulse_hw!(btn_fly_just, G),
        KEYCODE_T => pulse_hw!(btn_chat_just, T),
        KEYCODE_SLASH => pulse_hw!(btn_slash_just, Slash),
        KEYCODE_0..=KEYCODE_9 if down => {
            let slot = if key_code == KEYCODE_0 { 9 } else { (key_code - KEYCODE_0 - 1) as u8 };
            ctx.touch_tracker.selected_hotbar = Some(slot);
        }
        _ => {}
    }
}
