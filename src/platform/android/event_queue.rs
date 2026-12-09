//! Lock-free atomics and short-locked UI-to-render input event queue for Android JNI.
//! Prevents Android UI/input callbacks from blocking on `GAME_INSTANCE` while a frame renders (ANR fix).

#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;

use super::input_bridge::classify_app_ui_kind;
use super::lifecycle::AndroidGameContext;
use super::pointer_keyboard::MOUSE_EVENT_HOVER_EXIT;

const BACKEND_UNKNOWN: u8 = 0;
const BACKEND_VULKAN: u8 = 1;
const BACKEND_OPENGL: u8 = 2;
const BACKEND_SOFTWARE: u8 = 3;

static SOFT_KEYBOARD_VISIBLE: AtomicBool = AtomicBool::new(false);
static CACHED_TEXT_INPUT_ACTIVE: AtomicBool = AtomicBool::new(false);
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
    Mouse {
        event_type: i32,
        x_or_dx: f32,
        y_or_dy: f32,
        screen_w: f32,
        screen_h: f32,
        buttons_mask: i32,
        scroll_y: f32,
    },
    PointerCapture(bool),
    InputDevicesConnected {
        has_mouse: bool,
        has_keyboard: bool,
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

pub(super) fn set_cached_text_input_active(active: bool) {
    CACHED_TEXT_INPUT_ACTIVE.store(active, Ordering::Release);
}

pub(super) fn is_cached_text_input_active() -> bool {
    CACHED_TEXT_INPUT_ACTIVE.load(Ordering::Acquire)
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
            ctx.mouse_kb.on_touch_takeover();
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
        PendingUiEvent::Mouse {
            event_type,
            x_or_dx,
            y_or_dy,
            screen_w,
            screen_h,
            buttons_mask,
            scroll_y,
        } => {
            if event_type != MOUSE_EVENT_HOVER_EXIT {
                if !ctx.physical_input_active {
                    ctx.touch_tracker.cancel_touches();
                }
                ctx.physical_input_active = true;
                ctx.app.is_gamepad_active = false;
            }
            let ui_kind = classify_app_ui_kind(&ctx.app);
            ctx.mouse_kb.handle_mouse_event(
                event_type,
                x_or_dx,
                y_or_dy,
                screen_w,
                screen_h,
                ctx.width as f32,
                ctx.height as f32,
                buttons_mask,
                scroll_y,
                ui_kind,
            );
        }
        PendingUiEvent::PointerCapture(captured) => {
            ctx.mouse_kb.set_pointer_captured(captured);
        }
        PendingUiEvent::InputDevicesConnected {
            has_mouse,
            has_keyboard,
        } => {
            ctx.mouse_kb.set_connected_devices(has_mouse, has_keyboard);
        }
        PendingUiEvent::PhysicalInput => {
            if !ctx.physical_input_active {
                ctx.touch_tracker.cancel_touches();
            }
            ctx.physical_input_active = true;
            ctx.app.is_gamepad_active = false;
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
    // Backwards-compatible fallback for gamepad button codes (`96..=110`) routed via `nativeKeyEvent`.
    if (96..=110).contains(&key_code) && ctx.gamepad.handle_key_event(key_code, down) {
        return;
    }

    const KEYCODE_ENTER: i32 = 66;
    const KEYCODE_DEL: i32 = 67;
    const KEYCODE_FORWARD_DEL: i32 = 112;
    const KEYCODE_NUMPAD_ENTER: i32 = 160;
    let is_ime_control_key = matches!(
        key_code,
        KEYCODE_ENTER | KEYCODE_DEL | KEYCODE_FORWARD_DEL | KEYCODE_NUMPAD_ENTER
    );
    let from_soft_ime =
        ctx.soft_keyboard_visible && is_ime_control_key && !ctx.mouse_kb.keyboard_active;

    if down && !from_soft_ime {
        if !ctx.physical_input_active {
            ctx.touch_tracker.cancel_touches();
        }
        ctx.physical_input_active = true;
        ctx.app.is_gamepad_active = false;
    }

    let was_kb_active = ctx.mouse_kb.keyboard_active;
    let _ = ctx.mouse_kb.handle_key_event(key_code, down);
    if from_soft_ime {
        ctx.mouse_kb.keyboard_active = was_kb_active;
    }
}
