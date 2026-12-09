//! Android native application context, surface aspect sync, and frame step JNI entrypoints.
//! Owns global `GAME_INSTANCE` state and drives `RustCraftApp::update_and_render` per frame.

#![allow(non_snake_case)]
#![allow(dead_code)]

use std::ffi::CStr;
use std::sync::Mutex;
use std::time::Instant;

use jni_sys::{jboolean, jclass, jfloat, jint, jobject, jstring, JNIEnv, JNI_FALSE, JNI_TRUE};

use crate::app::{CameraPerspective, RustCraftApp, HEIGHT, WIDTH};
use crate::core::settings::JumpMode;

use super::event_queue::{
    drain_pending_events, set_cached_backend, set_cached_soft_keyboard,
    set_cached_text_input_active,
};
use super::ffi::*;
use super::gamepad::AndroidGamepadState;
use super::input_bridge::{build_frame_input, classify_app_ui_kind, sync_soft_keyboard_state};
use super::overlay::OverlayStatus;
use super::pointer_keyboard::AndroidMouseKeyboardState;
use super::touch::TouchTracker;

pub struct AndroidGameContext {
    pub app: RustCraftApp,
    pub native_window: *mut ANativeWindow,
    pub touch_tracker: TouchTracker,
    pub mouse_kb: AndroidMouseKeyboardState,
    pub gamepad: AndroidGamepadState,
    pub touch_used_this_frame: bool,
    pub last_frame_time: Instant,
    pub width: usize,
    pub height: usize,
    pub physical_width: i32,
    pub physical_height: i32,
    pub audio_muted_before_pause: bool,
    pub audio_paused_by_lifecycle: bool,
    pub soft_keyboard_visible: bool,
    pub physical_input_active: bool,
    pub prev_auto_ime_context: bool,
}

unsafe impl Send for AndroidGameContext {}
unsafe impl Sync for AndroidGameContext {}

pub(super) static GAME_INSTANCE: Mutex<Option<AndroidGameContext>> = Mutex::new(None);

pub(super) fn pause_audio(ctx: &mut AndroidGameContext) {
    if !ctx.audio_paused_by_lifecycle {
        ctx.audio_muted_before_pause = ctx.app.audio.is_muted();
        ctx.audio_paused_by_lifecycle = true;
    }
    ctx.app.audio.set_muted(true);
}

pub(super) fn resume_audio(ctx: &mut AndroidGameContext) {
    if ctx.audio_paused_by_lifecycle {
        ctx.app.audio.set_muted(ctx.audio_muted_before_pause);
        ctx.audio_paused_by_lifecycle = false;
    }
}

pub(super) fn compute_render_dimensions(width: i32, height: i32) -> (usize, usize) {
    if width > 0 && height > 0 {
        crate::app::compute_render_dimensions(width as usize, height as usize)
    } else {
        (WIDTH, HEIGHT)
    }
}

pub(super) unsafe fn bind_or_resize_surface(
    env: *mut JNIEnv,
    ctx: &mut AndroidGameContext,
    surface: jobject,
    phys_w: i32,
    phys_h: i32,
) {
    if !ctx.native_window.is_null() {
        unsafe { ANativeWindow_release(ctx.native_window) };
        ctx.native_window = std::ptr::null_mut();
    }

    if !surface.is_null() {
        let window = unsafe { ANativeWindow_fromSurface(env, surface) };
        if !window.is_null() {
            let (native_w, native_h) = unsafe {
                (ANativeWindow_getWidth(window), ANativeWindow_getHeight(window))
            };
            let (surface_w, surface_h) = if native_w > 0 && native_h > 0 {
                (native_w, native_h)
            } else {
                (phys_w, phys_h)
            };
            if surface_w > 0 && surface_h > 0 {
                ctx.physical_width = surface_w;
                ctx.physical_height = surface_h;
                let (new_w, new_h) = compute_render_dimensions(surface_w, surface_h);
                if new_w != ctx.width || new_h != ctx.height {
                    ctx.width = new_w;
                    ctx.height = new_h;
                    ctx.app.resize(new_w, new_h);
                }
                // DLACZEGO: Size the ANativeWindow buffer to the logical render dimensions so
                // Android SurfaceFlinger/HWC performs fullscreen upscaling in hardware instead
                // of a 2.5M-pixel CPU scaling loop every frame.
                unsafe {
                    ANativeWindow_setBuffersGeometry(
                        window,
                        ctx.width as i32,
                        ctx.height as i32,
                        WINDOW_FORMAT_RGBA_8888,
                    );
                }
            }
            ctx.native_window = window;
        }
    } else if phys_w > 0 && phys_h > 0 {
        ctx.physical_width = phys_w;
        ctx.physical_height = phys_h;
        let (new_w, new_h) = compute_render_dimensions(phys_w, phys_h);
        if new_w != ctx.width || new_h != ctx.height {
            ctx.width = new_w;
            ctx.height = new_h;
            ctx.app.resize(new_w, new_h);
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeInit(
    env: *mut JNIEnv,
    _class: jclass,
    width: jint,
    height: jint,
    seed: jint,
    internal_files_dir: jstring,
) -> jboolean {
    android_log(
        ANDROID_LOG_INFO,
        "RustCraftNative",
        "nativeInit starting...",
    );

    if !internal_files_dir.is_null() {
        let save_dir = unsafe {
            if let Some(get_utf_chars) = (**env).GetStringUTFChars {
                if let Some(release_utf_chars) = (**env).ReleaseStringUTFChars {
                    let c_str_ptr = get_utf_chars(env, internal_files_dir, std::ptr::null_mut());
                    if !c_str_ptr.is_null() {
                        let dir = CStr::from_ptr(c_str_ptr)
                            .to_str()
                            .ok()
                            .map(|path_str| std::path::PathBuf::from(path_str).join("saves"));
                        release_utf_chars(env, internal_files_dir, c_str_ptr);
                        dir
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
        if let Some(dir) = save_dir {
            crate::world::storage::set_custom_save_dir(dir);
        }
    }

    let has_saved_settings = crate::world::storage::settings_file_path().exists();
    let initial_seed = if seed == 0 { 1337 } else { seed as u32 };
    let (render_w, render_h) = compute_render_dimensions(width, height);

    // Try hardware WGPU Vulkan first with automatic GLES fallback, then software fallback.
    let mut app = RustCraftApp::new(render_w, render_h, "vulkan", initial_seed);
    if !has_saved_settings {
        let caps = crate::platform::capabilities();
        app.settings.jump_mode = JumpMode::AutoJump;
        app.settings.debug_overlay = false;
        app.settings.render_distance = caps.default_render_distance;
        app.renderer.render_distance = caps.default_render_distance;
    }

    let backend_name = app.renderer.backend_name();
    set_cached_backend(backend_name);
    let (api, adapter, driver) = app.renderer.renderer_info();
    let startup_msg = format!(
        "Renderer ready: backend={} ({}) adapter='{}' driver='{}' logical={}x{}",
        backend_name, api, adapter, driver, render_w, render_h
    );
    android_log(ANDROID_LOG_INFO, "RustCraftNative", &startup_msg);

    let ctx = AndroidGameContext {
        app,
        native_window: std::ptr::null_mut(),
        touch_tracker: TouchTracker::new(),
        mouse_kb: AndroidMouseKeyboardState::default(),
        gamepad: AndroidGamepadState::default(),
        touch_used_this_frame: false,
        last_frame_time: Instant::now(),
        width: render_w,
        height: render_h,
        physical_width: width,
        physical_height: height,
        audio_muted_before_pause: false,
        audio_paused_by_lifecycle: false,
        soft_keyboard_visible: false,
        physical_input_active: false,
        prev_auto_ime_context: false,
    };

    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        *lock = Some(ctx);
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeSetSurface(
    env: *mut JNIEnv,
    _class: jclass,
    surface: jobject,
) {
    if let Ok(mut lock) = GAME_INSTANCE.lock() {
        if let Some(ctx) = lock.as_mut() {
            unsafe { bind_or_resize_surface(env, ctx, surface, 0, 0) };
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_rustcraft_game_RustCraftNative_nativeStep(
    _env: *mut JNIEnv,
    _class: jclass,
    dt: jfloat,
) -> jint {
    let mut lock = match GAME_INSTANCE.lock() {
        Ok(l) => l,
        Err(_) => return -1,
    };
    let ctx = match lock.as_mut() {
        Some(c) => c,
        None => return -2,
    };

    drain_pending_events(ctx);

    let delta_time = if dt > 0.0 && dt < 0.25 {
        dt
    } else {
        let now = Instant::now();
        let elapsed = now.duration_since(ctx.last_frame_time).as_secs_f32();
        ctx.last_frame_time = now;
        elapsed.clamp(0.001, 0.1)
    };

    let ui_kind = classify_app_ui_kind(&ctx.app);
    ctx.touch_tracker.update_step(ui_kind, ctx.app.fly_mode);

    let (input, tapped_mp_server_box) = build_frame_input(ctx, ui_kind, delta_time);
    let dismiss_key = input.key_enter || input.key_escape || input.gp_east_just_pressed;
    let output = ctx.app.update_and_render(delta_time, &input);

    sync_soft_keyboard_state(ctx, tapped_mp_server_box, dismiss_key);
    set_cached_soft_keyboard(ctx.soft_keyboard_visible);
    set_cached_text_input_active(ctx.app.is_text_input_active());

    let post_ui_kind = classify_app_ui_kind(&ctx.app);
    let overlay_status = OverlayStatus {
        ui_kind: post_ui_kind,
        fly_mode: ctx.app.fly_mode,
        is_crouching: !ctx.app.fly_mode && ctx.app.crouch_toggled,
        is_sprinting: ctx.app.sprint_toggled,
        third_person: ctx.app.camera_perspective != CameraPerspective::FirstPerson,
        quests_enabled: ctx.app.quests.enabled,
        gamepad_active: ctx.app.is_gamepad_active,
    };

    if !ctx.native_window.is_null() {
        let mut buffer = ANativeWindow_Buffer {
            width: 0,
            height: 0,
            stride: 0,
            format: 0,
            bits: std::ptr::null_mut(),
            reserved: [0; 6],
        };

        if unsafe { ANativeWindow_lock(ctx.native_window, &mut buffer, std::ptr::null_mut()) } == 0
        {
            if !buffer.bits.is_null() {
                let width = ctx.width;
                let height = ctx.height;
                let pixel_data = ctx.app.pixel_buffer_mut();
                if !ctx.physical_input_active {
                    ctx.touch_tracker
                        .draw_overlay(pixel_data, width, height, overlay_status);
                }

                let dst_stride = buffer.stride as usize;
                let dst_w = buffer.width as usize;
                let dst_h = buffer.height as usize;
                let dst_ptr = buffer.bits as *mut u32;

                if dst_w == width && dst_h == height {
                    // Fast 1:1 row blit when SurfaceFlinger handles scaling in hardware.
                    for y in 0..height {
                        let src_row = &pixel_data[y * width..(y + 1) * width];
                        let dst_row = unsafe {
                            std::slice::from_raw_parts_mut(dst_ptr.add(y * dst_stride), width)
                        };
                        for (dst, &px) in dst_row.iter_mut().zip(src_row.iter()) {
                            let b_r_swap = ((px & 0x00FF0000) >> 16) | ((px & 0x000000FF) << 16);
                            *dst = 0xFF000000 | (px & 0x0000FF00) | b_r_swap;
                        }
                    }
                } else {
                    for y in 0..dst_h {
                        let src_y = y * height / dst_h.max(1);
                        let src_row = &pixel_data[src_y * width..(src_y + 1) * width];
                        let dst_row = unsafe {
                            std::slice::from_raw_parts_mut(dst_ptr.add(y * dst_stride), dst_w)
                        };
                        for (x, dst) in dst_row.iter_mut().enumerate() {
                            let src_x = x * width / dst_w.max(1);
                            let px = src_row[src_x];
                            let b_r_swap = ((px & 0x00FF0000) >> 16) | ((px & 0x000000FF) << 16);
                            *dst = 0xFF000000 | (px & 0x0000FF00) | b_r_swap;
                        }
                    }
                }
            }
            unsafe { ANativeWindow_unlockAndPost(ctx.native_window) };
        }
    }

    let mut flags: i32 = 0;
    if ctx.soft_keyboard_visible {
        flags |= 1;
    }
    if !post_ui_kind.is_playing() {
        flags |= 2;
    }
    let backend = ctx.app.renderer.backend_name();
    if backend == "android_software" || (!backend.contains("gl") && !backend.contains("vulkan")) {
        flags |= 4;
    }
    if output.quit_requested {
        flags |= 8;
        if ctx.app.local_session.is_some() {
            let _ = ctx.app.save_world_progress();
        }
    }
    if ctx.touch_tracker.pending_haptic_tick {
        ctx.touch_tracker.pending_haptic_tick = false;
        if ctx.app.settings.vibration {
            flags |= 16;
        }
    }
    if output.rumble_request.is_some() && ctx.app.settings.vibration {
        flags |= 32;
    }
    let want_pointer_capture = post_ui_kind.is_playing()
        && ctx.physical_input_active
        && (ctx.mouse_kb.mouse_active || ctx.mouse_kb.mouse_connected);
    if want_pointer_capture {
        flags |= 64;
    }

    flags
}

#[cfg(test)]
mod tests {
    use super::compute_render_dimensions;
    use crate::app::{HEIGHT, WIDTH};

    #[test]
    fn render_dimensions_preserve_logical_ui_scale_on_high_density_surfaces() {
        assert_eq!(compute_render_dimensions(2340, 1080), (1170, 540));
        assert_eq!(compute_render_dimensions(1920, 1080), (960, 540));
        assert_eq!(compute_render_dimensions(1024, 768), (720, 540));
        assert_eq!(compute_render_dimensions(1080, 1920), (540, 960));
        assert_eq!(compute_render_dimensions(720, 400), (720, 400));
        assert_eq!(compute_render_dimensions(0, 1080), (WIDTH, HEIGHT));
    }
}
