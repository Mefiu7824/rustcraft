//! Android JNI input, gamepad, keyboard/IME, surface resize, and lifecycle entrypoints.
//! Bridges Java Activity motion/gamepad/key/text/surface callbacks into `GAME_INSTANCE`.

#![allow(non_snake_case)]
#![allow(dead_code)]

use std::ffi::{CStr, CString};

use jni_sys::{jboolean, jclass, jfloat, jint, jobject, jstring, JNIEnv, JNI_FALSE, JNI_TRUE};

use crate::core::controls::KeyCode;

use super::ffi::*;
use super::input_bridge::classify_app_ui_kind;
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
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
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
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativePhysicalInputEvent(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
            ctx.physical_input_active = true;
        }
    }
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
            bind_or_resize_surface(env, ctx, surface, width, height);
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeOnKeyboardDismissed(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
            ctx.soft_keyboard_visible = false;
            ctx.app.cancel_ime();
            if ctx.app.chat.is_open {
                ctx.app.chat.close();
            }
            ctx.app.creative_search_focused = false;
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeGamepadConnected(
    _env: *mut JNIEnv,
    _class: jclass,
    connected: jboolean,
) {
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
            ctx.gamepad.set_connected(connected != JNI_FALSE);
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeGamepadKeyEvent(
    _env: *mut JNIEnv,
    _class: jclass,
    key_code: jint,
    is_down: jboolean,
) {
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
            ctx.gamepad.handle_key_event(key_code, is_down != JNI_FALSE);
        }
    }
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
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
            ctx.gamepad.handle_axis_event(
                axis_x, axis_y, axis_z, axis_rz, axis_lt, axis_rt, axis_hat_x, axis_hat_y,
            );
        }
    }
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
    if let Some(get_utf_chars) = (**env).GetStringUTFChars {
        if let Some(release_utf_chars) = (**env).ReleaseStringUTFChars {
            let c_str_ptr = get_utf_chars(env, text, std::ptr::null_mut());
            if !c_str_ptr.is_null() {
                if let Ok(input_str) = CStr::from_ptr(c_str_ptr).to_str() {
                    if let Ok(mut lock) = GAME_INSTANCE.lock() {
                        if let Some(ctx) = lock.as_mut() {
                            for ch in input_str.chars() {
                                ctx.touch_tracker.pending_typed_chars.push(ch);
                            }
                        }
                    }
                }
                release_utf_chars(env, text, c_str_ptr);
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeIsTextInputActive(
    _env: *mut JNIEnv,
    _class: jclass,
) -> jboolean {
    if let Ok(lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_ref() {
            if ctx.soft_keyboard_visible {
                return JNI_TRUE;
            }
        }
    }
    JNI_FALSE
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeKeyEvent(
    _env: *mut JNIEnv,
    _class: jclass,
    key_code: jint,
    is_down: jboolean,
) {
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

    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
            let down = is_down != JNI_FALSE;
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
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeSaveAndPause(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    android_log(ANDROID_LOG_INFO, "RustCraftNative", "nativeSaveAndPause called");
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
            ctx.touch_tracker.cancel_touches();
            ctx.gamepad.reset_transient();
            pause_audio(ctx);
            let _ = crate::world::storage::save_current_world(
                &mut ctx.app.world,
                &ctx.app.camera,
                &ctx.app.player,
                ctx.app.save_slot,
                None,
            );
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
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeDestroy(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    android_log(ANDROID_LOG_INFO, "RustCraftNative", "nativeDestroy called");
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(mut ctx) = lock.take() {
            let _ = crate::world::storage::save_current_world(
                &mut ctx.app.world,
                &ctx.app.camera,
                &ctx.app.player,
                ctx.app.save_slot,
                None,
            );
            if !ctx.native_window.is_null() {
                ANativeWindow_release(ctx.native_window);
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeGetRendererBackend(
    env: *mut JNIEnv,
    _class: jclass,
) -> jstring {
    let backend_name = if let Ok(lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_ref() {
            ctx.app.renderer.backend_name()
        } else {
            "unknown"
        }
    } else {
        "unknown"
    };

    if let Ok(c_str) = CString::new(backend_name) {
        if let Some(new_string) = (**env).NewStringUTF {
            return new_string(env, c_str.as_ptr());
        }
    }
    std::ptr::null_mut()
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeIsHardwareAccelerated(
    _env: *mut JNIEnv,
    _class: jclass,
) -> jboolean {
    if let Ok(lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_ref() {
            let backend = ctx.app.renderer.backend_name();
            if backend == "opengl" || backend == "vulkan" || backend.starts_with("gl") {
                return JNI_TRUE;
            }
        }
    }
    JNI_FALSE
}
