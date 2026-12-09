//! Android JNI input, gamepad, keyboard/IME, surface resize, and lifecycle entrypoints.
//! Bridges Java Activity motion/gamepad/key/text/surface callbacks into `GAME_INSTANCE`.

#![allow(non_snake_case)]
#![allow(dead_code)]

use std::ffi::{CStr, CString};

use jni_sys::{jboolean, jclass, jfloat, jint, jobject, jstring, JNIEnv, JNI_FALSE, JNI_TRUE};

use super::event_queue::{
    cached_backend_name, cached_is_hardware_accelerated, clear_pending_events,
    is_cached_text_input_active, push_ui_event, PendingUiEvent,
};
use super::ffi::*;
use super::lifecycle::{bind_or_resize_surface, pause_audio, resume_audio, GAME_INSTANCE};

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeTouchEvent(
    _env: *mut JNIEnv,
    _class: jclass,
    action: jint,
    pointer_id: jint,
    x: jfloat,
    y: jfloat,
    screen_w: jfloat,
    screen_h: jfloat,
) {
    push_ui_event(PendingUiEvent::Touch {
        action,
        pointer_id,
        x,
        y,
        screen_w,
        screen_h,
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativePhysicalInputEvent(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    push_ui_event(PendingUiEvent::PhysicalInput);
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeMouseEvent(
    _env: *mut JNIEnv,
    _class: jclass,
    event_type: jint,
    x_or_dx: jfloat,
    y_or_dy: jfloat,
    screen_w: jfloat,
    screen_h: jfloat,
    buttons_mask: jint,
    scroll_y: jfloat,
) {
    push_ui_event(PendingUiEvent::Mouse {
        event_type,
        x_or_dx,
        y_or_dy,
        screen_w,
        screen_h,
        buttons_mask,
        scroll_y,
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativePointerCaptureChanged(
    _env: *mut JNIEnv,
    _class: jclass,
    captured: jboolean,
) {
    push_ui_event(PendingUiEvent::PointerCapture(captured != JNI_FALSE));
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeInputDevicesConnected(
    _env: *mut JNIEnv,
    _class: jclass,
    has_mouse: jboolean,
    has_keyboard: jboolean,
) {
    push_ui_event(PendingUiEvent::InputDevicesConnected {
        has_mouse: has_mouse != JNI_FALSE,
        has_keyboard: has_keyboard != JNI_FALSE,
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeSurfaceChanged(
    env: *mut JNIEnv,
    _class: jclass,
    surface: jobject,
    width: jint,
    height: jint,
) {
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
            unsafe { bind_or_resize_surface(env, ctx, surface, width, height) };
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeOnKeyboardDismissed(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    push_ui_event(PendingUiEvent::KeyboardDismissed);
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeGamepadConnected(
    _env: *mut JNIEnv,
    _class: jclass,
    connected: jboolean,
) {
    push_ui_event(PendingUiEvent::GamepadConnected(connected != JNI_FALSE));
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeGamepadKeyEvent(
    _env: *mut JNIEnv,
    _class: jclass,
    key_code: jint,
    is_down: jboolean,
) {
    push_ui_event(PendingUiEvent::GamepadKey {
        key_code,
        down: is_down != JNI_FALSE,
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeAxisEvent(
    _env: *mut JNIEnv,
    _class: jclass,
    axis_x: jfloat,
    axis_y: jfloat,
    axis_z: jfloat,
    axis_rz: jfloat,
    axis_lt: jfloat,
    axis_rt: jfloat,
    axis_hat_x: jfloat,
    axis_hat_y: jfloat,
) {
    push_ui_event(PendingUiEvent::Axis {
        axis_x,
        axis_y,
        axis_z,
        axis_rz,
        axis_lt,
        axis_rt,
        axis_hat_x,
        axis_hat_y,
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeTextInput(
    env: *mut JNIEnv,
    _class: jclass,
    text: jstring,
) {
    if text.is_null() {
        return;
    }
    let text_owned = unsafe {
        if let Some(get_utf_chars) = (**env).GetStringUTFChars {
            if let Some(release_utf_chars) = (**env).ReleaseStringUTFChars {
                let c_str_ptr = get_utf_chars(env, text, std::ptr::null_mut());
                if !c_str_ptr.is_null() {
                    let owned = CStr::from_ptr(c_str_ptr).to_str().ok().map(str::to_owned);
                    release_utf_chars(env, text, c_str_ptr);
                    owned
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some(input_str) = text_owned {
        push_ui_event(PendingUiEvent::TextInput(input_str));
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeIsTextInputActive(
    _env: *mut JNIEnv,
    _class: jclass,
) -> jboolean {
    if is_cached_text_input_active() {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeKeyEvent(
    _env: *mut JNIEnv,
    _class: jclass,
    key_code: jint,
    is_down: jboolean,
) {
    push_ui_event(PendingUiEvent::Key {
        key_code,
        down: is_down != JNI_FALSE,
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeSaveAndPause(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    android_log(ANDROID_LOG_INFO, "RustCraftNative", "nativeSaveAndPause called");
    clear_pending_events();
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
            ctx.touch_tracker.cancel_touches();
            ctx.mouse_kb.reset_all();
            ctx.gamepad.reset_transient();
            pause_audio(ctx);
            if ctx.app.local_session.is_some() {
                let _ = ctx.app.save_world_progress();
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeResume(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
            resume_audio(ctx);
            ctx.last_frame_time = std::time::Instant::now();
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeDestroy(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    android_log(ANDROID_LOG_INFO, "RustCraftNative", "nativeDestroy called");
    clear_pending_events();
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(mut ctx) = lock.take() {
            if ctx.app.local_session.is_some() {
                let _ = ctx.app.save_world_progress();
            }
            if !ctx.native_window.is_null() {
                unsafe { ANativeWindow_release(ctx.native_window) };
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeGetRendererBackend(
    env: *mut JNIEnv,
    _class: jclass,
) -> jstring {
    let backend_name = cached_backend_name();
    if let Ok(c_str) = CString::new(backend_name) {
        unsafe {
            if let Some(new_string) = (**env).NewStringUTF {
                return new_string(env, c_str.as_ptr());
            }
        }
    }
    std::ptr::null_mut()
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeIsHardwareAccelerated(
    _env: *mut JNIEnv,
    _class: jclass,
) -> jboolean {
    if cached_is_hardware_accelerated() {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}
