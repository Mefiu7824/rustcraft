//! WebAssembly frontend bindings (`WebGame`) with WebGL2 GPU acceleration and CPU fallback.

pub mod gamepad;
pub mod input;
pub mod net;
pub mod storage;
pub mod webgl;
pub mod workers;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;
#[cfg(target_arch = "wasm32")]
use web_sys::HtmlCanvasElement;

#[cfg(target_arch = "wasm32")]
use crate::app::{GameState, RumbleRequest, RustCraftApp, HEIGHT, WIDTH};
#[cfg(target_arch = "wasm32")]
use crate::features::audio::soundtrack::SoundtrackCategory;
#[cfg(target_arch = "wasm32")]
use crate::features::player::GameMode;
#[cfg(target_arch = "wasm32")]
use gamepad::WebGamepadState;
#[cfg(target_arch = "wasm32")]
use input::WebInputState;
#[cfg(target_arch = "wasm32")]
use webgl::WebGl2Renderer;

#[cfg(target_arch = "wasm32")]
const FLAG_PLAYING: u32 = 1 << 0;
#[cfg(target_arch = "wasm32")]
const FLAG_CAPTURE_MOUSE: u32 = 1 << 1;
#[cfg(target_arch = "wasm32")]
const FLAG_RELEASE_MOUSE: u32 = 1 << 2;
#[cfg(target_arch = "wasm32")]
const FLAG_TOGGLE_FULLSCREEN: u32 = 1 << 3;
#[cfg(target_arch = "wasm32")]
const FLAG_QUIT_REQUESTED: u32 = 1 << 4;
#[cfg(target_arch = "wasm32")]
const FLAG_CHAT_OPEN: u32 = 1 << 5;
#[cfg(target_arch = "wasm32")]
const FLAG_TEXT_INPUT_ACTIVE: u32 = 1 << 6;
#[cfg(target_arch = "wasm32")]
const FLAG_GAMEPAD_ACTIVE: u32 = 1 << 7;
#[cfg(target_arch = "wasm32")]
const FLAG_CURSOR_HIDDEN: u32 = 1 << 8;
#[cfg(target_arch = "wasm32")]
const FLAG_HAS_RUMBLE: u32 = 1 << 9;

/// Number of interleaved stereo `f32` samples per Web Audio scheduling chunk (1024 frames).
#[cfg(target_arch = "wasm32")]
const AUDIO_CHUNK_SAMPLES: usize = 2048;

/// WebAssembly entry point wrapping `RustCraftApp` for browser execution.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub struct WebGame {
    app: RustCraftApp,
    webgl: Option<WebGl2Renderer>,
    rgba_bytes: Vec<u8>,
    audio_scratch: Vec<f32>,
    input: WebInputState,
    gamepad: WebGamepadState,
    last_rumble: Option<RumbleRequest>,
    last_title: String,
    fps_frames: u32,
    fps_accum: f32,
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
impl WebGame {
    /// Creates a new WebAssembly game instance attached to `<canvas id="canvas_id">`,
    /// initializing WebGL2 GPU rendering with automatic fallback to the CPU software rasterizer.
    #[wasm_bindgen(constructor)]
    pub fn new(canvas_id: &str, seed: Option<u32>) -> Result<WebGame, JsValue> {
        console_error_panic_hook::set_once();

        let window =
            web_sys::window().ok_or_else(|| JsValue::from_str("Missing global window object"))?;
        let document = window
            .document()
            .ok_or_else(|| JsValue::from_str("Missing document object"))?;
        let canvas = document.get_element_by_id(canvas_id).ok_or_else(|| {
            JsValue::from_str(&format!("Canvas element not found with ID '{canvas_id}'"))
        })?;
        let canvas: HtmlCanvasElement = canvas.dyn_into::<HtmlCanvasElement>()?;
        canvas.set_width(WIDTH as u32);
        canvas.set_height(HEIGHT as u32);

        let initial_seed = seed.unwrap_or_else(crate::cli::generate_random_seed);
        let mut app = RustCraftApp::new(WIDTH, HEIGHT, "software", initial_seed);

        let webgl = match WebGl2Renderer::new(&canvas, &app.renderer.textures, WIDTH, HEIGHT) {
            Ok(ren) => {
                app.set_direct_gpu_3d(
                    true,
                    "webgl2",
                    "WebGL2 (OpenGL ES 3.0)".to_owned(),
                    ren.gpu_name(),
                    ren.vendor_name(),
                );
                Some(ren)
            }
            Err(err) => {
                web_sys::console::warn_1(&JsValue::from_str(&format!(
                    "WebGL2 unavailable, falling back to CPU software rasterizer: {err}"
                )));
                None
            }
        };

        Ok(WebGame {
            app,
            webgl,
            rgba_bytes: vec![255u8; WIDTH * HEIGHT * 4],
            audio_scratch: vec![0.0f32; AUDIO_CHUNK_SAMPLES],
            input: WebInputState::default(),
            gamepad: WebGamepadState::default(),
            last_rumble: None,
            last_title: String::new(),
            fps_frames: 0,
            fps_accum: 0.0,
        })
    }

    pub fn is_webgl_active(&self) -> bool {
        self.webgl.is_some()
    }

    pub fn renderer_label(&self) -> String {
        if let Some(gl) = &self.webgl {
            format!("WebGL2 GPU ({})", gl.gpu_name())
        } else {
            "CPU Software Rasterizer".to_owned()
        }
    }

    pub fn get_width(&self) -> usize {
        WIDTH
    }

    pub fn get_height(&self) -> usize {
        HEIGHT
    }

    pub fn get_rgba_ptr(&self) -> *const u8 {
        self.rgba_bytes.as_ptr()
    }

    pub fn get_rgba_len(&self) -> usize {
        self.rgba_bytes.len()
    }

    pub fn get_audio_ptr(&self) -> *const f32 {
        self.audio_scratch.as_ptr()
    }

    pub fn mix_audio_chunk(&mut self) -> usize {
        if self.app.audio.mix_sync_chunk(&mut self.audio_scratch) {
            self.audio_scratch.len()
        } else {
            0
        }
    }

    pub fn on_key_event(
        &mut self,
        code: &str,
        key: &str,
        pressed: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
    ) {
        self.input.on_key_event(code, key, pressed, ctrl, alt, meta);
    }

    pub fn set_mouse_pos(&mut self, x: f32, y: f32) {
        self.input.mouse_pos = Some((x, y));
    }

    pub fn set_mouse_valid(&mut self, valid: bool) {
        if !valid {
            self.input.mouse_pos = None;
        }
    }

    pub fn add_mouse_delta(&mut self, dx: f32, dy: f32) {
        self.input.mouse_dx += dx;
        self.input.mouse_dy += dy;
    }

    pub fn set_mouse_button(&mut self, button: i16, pressed: bool) {
        self.input.set_mouse_button(button, pressed);
    }

    pub fn add_scroll_delta(&mut self, delta: f32) {
        self.input.scroll_delta += delta;
    }

    pub fn set_pointer_locked(&mut self, locked: bool) {
        self.input.is_pointer_locked = locked;
    }

    pub fn clear_inputs(&mut self) {
        self.input.clear_inputs();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_gamepad(
        &mut self,
        connected: bool,
        lx: f32,
        ly: f32,
        rx: f32,
        ry: f32,
        lt: f32,
        rt: f32,
        buttons_mask: u32,
    ) {
        self.gamepad
            .set_raw(connected, lx, ly, rx, ry, lt, rt, buttons_mask);
    }

    pub fn request_pause(&mut self) {
        self.app.pause_from_platform();
    }

    pub fn step(&mut self, dt: f32) -> u32 {
        let clamped_dt = dt.clamp(0.0001, 0.1);
        self.fps_frames = self.fps_frames.saturating_add(1);
        self.fps_accum += clamped_dt;
        if self.fps_accum >= 0.5 {
            self.app.fps_display = (self.fps_frames as f32 / self.fps_accum).round() as u32;
            self.fps_frames = 0;
            self.fps_accum = 0.0;
        }

        let gp_frame = self.gamepad.update(clamped_dt);
        let input_snapshot = self.input.build_input_state(&gp_frame);
        let output = self.app.update_and_render(clamped_dt, &input_snapshot);

        if let Some(webgl) = &mut self.webgl {
            webgl.render_frame(&mut self.app, &mut self.rgba_bytes);
        } else {
            let pixel_buf = self.app.pixel_buffer();
            for (&p, dst) in pixel_buf.iter().zip(self.rgba_bytes.chunks_exact_mut(4)) {
                dst[0] = ((p >> 16) & 0xFF) as u8;
                dst[1] = ((p >> 8) & 0xFF) as u8;
                dst[2] = (p & 0xFF) as u8;
                dst[3] = 255;
            }
        }

        self.last_rumble = output.rumble_request;
        self.last_title = output.title;

        let mut flags = 0u32;
        if output.is_playing {
            flags |= FLAG_PLAYING;
        }
        if output.request_capture_mouse {
            flags |= FLAG_CAPTURE_MOUSE;
        }
        if output.request_release_mouse {
            flags |= FLAG_RELEASE_MOUSE;
        }
        if output.toggle_fullscreen {
            flags |= FLAG_TOGGLE_FULLSCREEN;
        }
        if output.quit_requested {
            flags |= FLAG_QUIT_REQUESTED;
        }
        if self.app.chat.is_open {
            flags |= FLAG_CHAT_OPEN;
        }
        if self.app.is_text_input_active() {
            flags |= FLAG_TEXT_INPUT_ACTIVE;
        }
        if self.app.is_gamepad_active {
            flags |= FLAG_GAMEPAD_ACTIVE;
        }
        if output.cursor_visible == Some(false) {
            flags |= FLAG_CURSOR_HIDDEN;
        }
        if self.last_rumble.is_some() {
            flags |= FLAG_HAS_RUMBLE;
        }
        flags
    }

    pub fn rumble_strong(&self) -> f32 {
        self.last_rumble.map(|r| r.strong).unwrap_or(0.0)
    }

    pub fn rumble_weak(&self) -> f32 {
        self.last_rumble.map(|r| r.weak).unwrap_or(0.0)
    }

    pub fn rumble_duration_ms(&self) -> u32 {
        self.last_rumble.map(|r| r.duration_ms).unwrap_or(0)
    }

    pub fn frame_title(&self) -> String {
        self.last_title.clone()
    }

    pub fn chat_is_open(&self) -> bool {
        self.app.chat.is_open
    }

    pub fn chat_copy_text(&self) -> String {
        self.app.chat.selected_copy_text().unwrap_or_default()
    }

    pub fn paste_chat_text(&mut self, text: String) {
        self.app.chat.paste_clipboard_text(&text);
    }

    pub fn paste_text(&mut self, text: String) {
        crate::platform::clipboard::set_clipboard(&text);
        if self.app.chat.is_open {
            self.app.chat.paste_clipboard_text(&text);
        } else {
            self.input.push_pasted_text(&text);
        }
    }

    pub fn set_clipboard_text(&mut self, text: String) {
        crate::ui::clipboard::set_clipboard(&text);
    }

    pub fn get_clipboard_text(&self) -> String {
        crate::ui::clipboard::get_clipboard()
    }

    pub fn music_effective_volume(&self) -> f32 {
        if self.app.settings.mute_audio {
            0.0
        } else {
            (self.app.settings.master_volume * self.app.settings.music_volume).clamp(0.0, 1.0)
        }
    }

    pub fn music_context_code(&self) -> u8 {
        match self.app.state {
            GameState::Playing
            | GameState::Paused
            | GameState::AchievementTree
            | GameState::Questbook
            | GameState::Inventory
            | GameState::Chest { .. }
            | GameState::Furnace { .. }
            | GameState::VillagerTrade { .. }
            | GameState::DeathScreen
            | GameState::WorldMap => match self.app.player.gamemode {
                GameMode::Creative | GameMode::Spectator => 2,
                GameMode::Survival | GameMode::Adventure => 1,
            },
            _ => 0,
        }
    }

    pub fn music_biome_name(&self) -> String {
        self.app
            .soundtrack
            .current_biome
            .map(|b| b.enum_name().to_string())
            .unwrap_or_default()
    }

    pub fn sync_external_music(
        &mut self,
        playing: bool,
        title: &str,
        artist: &str,
        category_code: u8,
        progress: f32,
        duration_sec: f32,
    ) {
        let category = match category_code {
            0 => SoundtrackCategory::Menu,
            1 => SoundtrackCategory::Survival,
            2 => SoundtrackCategory::Creative,
            _ => SoundtrackCategory::Uncategorized,
        };
        self.app
            .soundtrack
            .set_external_playback(playing, title, artist, category, progress, duration_sec);
    }

    pub fn language_code(&self) -> String {
        self.app.settings.language.code().to_string()
    }

    pub fn has_active_world_session(&self) -> bool {
        self.app.has_active_world_session()
    }

    pub fn save_and_prepare_quit(&mut self) {
        self.app.save_for_web_quit();
    }
}
