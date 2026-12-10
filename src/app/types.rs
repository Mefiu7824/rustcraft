//! Podstawowe typy stanu aplikacji (`GameState`, `PreviousMenu`, `InputState`, `AppOutput`, `CameraPerspective`, `FishingBobber`).

use std::sync::mpsc;

use crate::core::math::{IVec3, Vec3};
use crate::world::World;

/// Default framebuffer render width.
pub const WIDTH: usize = 960;

/// Default framebuffer render height.
pub const HEIGHT: usize = 540;

/// Computes logical render buffer dimensions that preserve the physical window's aspect ratio
/// while keeping the logical UI readable across 4:3, 16:9, ultrawide, square, and portrait screens.
pub fn compute_render_dimensions(phys_w: usize, phys_h: usize) -> (usize, usize) {
    if phys_w == 0 || phys_h == 0 {
        return (WIDTH, HEIGHT);
    }
    let short_phys = phys_w.min(phys_h) as f32;
    let long_phys = phys_w.max(phys_h) as f32;
    const MAX_LONG_SIDE: f32 = 1280.0;
    let scale = (short_phys / HEIGHT as f32)
        .max(long_phys / MAX_LONG_SIDE)
        .max(1.0);
    (
        (phys_w as f32 / scale).round().max(1.0) as usize,
        (phys_h as f32 / scale).round().max(1.0) as usize,
    )
}

/// Maximum number of selectable world save slots.
pub const MAX_SAVE_SLOTS: u8 = 32;

/// Originating menu state for submenus (e.g. Settings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviousMenu {
    /// Settings opened from the main menu.
    MainMenu,
    /// Settings opened from the in-game pause menu.
    Paused,
    /// Opened from settings menu.
    Settings,
    /// Opened from multiplayer menu.
    MultiplayerMenu,
}

/// Live stage & progress snapshot displayed on the fullscreen loading screen.
#[derive(Clone, Debug, Default)]
pub struct LoadingProgressSnapshot {
    pub title: String,
    pub subtitle: String,
    pub stage: String,
    pub detail: String,
    pub progress: Option<f32>,
}

/// Thread-safe handle allowing background world/server loaders to publish real-time UI stages.
#[derive(Clone)]
pub struct LoadingProgressTracker {
    inner: std::sync::Arc<std::sync::Mutex<LoadingProgressSnapshot>>,
}

impl LoadingProgressTracker {
    pub fn new(
        title: impl Into<String>,
        subtitle: impl Into<String>,
        stage: impl Into<String>,
        detail: impl Into<String>,
        progress: Option<f32>,
    ) -> Self {
        Self {
            inner: std::sync::Arc::new(std::sync::Mutex::new(LoadingProgressSnapshot {
                title: title.into(),
                subtitle: subtitle.into(),
                stage: stage.into(),
                detail: detail.into(),
                progress,
            })),
        }
    }

    pub fn set_stage(&self, stage: impl Into<String>, progress: Option<f32>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.stage = stage.into();
            guard.progress = progress;
        }
    }

    pub fn set_stage_with_detail(
        &self,
        stage: impl Into<String>,
        detail: impl Into<String>,
        progress: Option<f32>,
    ) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.stage = stage.into();
            guard.detail = detail.into();
            guard.progress = progress;
        }
    }

    pub fn snapshot(&self) -> LoadingProgressSnapshot {
        self.inner
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

/// Active background singleplayer world generation/loading job with live progress reporting.
pub struct WorldLoadTask {
    pub rx: mpsc::Receiver<WorldLoadResult>,
    pub progress: LoadingProgressTracker,
}

/// Result of asynchronous background world loading.
pub enum WorldLoadResult {
    /// Fully prepared singleplayer `LocalServerSession` ready for zero-freeze transition into `Playing`.
    PreparedLocal {
        session: Box<crate::features::server::LocalServerSession>,
        thin_world: World,
        player: crate::features::player::Player,
        start_pos: Vec3,
        achievements: crate::features::player::AchievementProgress,
        quests: crate::features::player::QuestProgress,
        waypoints: Vec<crate::ui::minimap::Waypoint>,
    },
    /// Completed background world save & server shutdown before returning to Main Menu.
    ReturnedToMainMenu {
        updated_slot: Option<(u8, crate::features::world::SaveMetadata)>,
    },
    /// Successfully loaded world instance and optional player position.
    Success(World, Option<Vec3>),
    /// Error description if world loading failed.
    Error(String),
}

/// Active gameplay authority session mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveSessionMode {
    /// No active server session (menus / legacy unit-test headless world).
    None,
    /// Singleplayer running in-process `ServerCore` (`LocalServerSession`).
    Local,
    /// Connected to remote dedicated/LAN/relay server via `NetworkClient`.
    Remote,
    /// Hosting `EmbeddedServer` + connected local `NetworkClient`.
    HostedLocal,
}

/// Active top-level game state.
pub enum GameState {
    /// Main splash / start screen.
    MainMenu,
    /// World save slot carousel / selector.
    SaveSelect,
    /// New world creation dialogue.
    CreateWorld,
    /// Video / graphics settings menu.
    Settings(PreviousMenu),
    /// Key & controller remapping menu (PC only).
    ControlsRebind(PreviousMenu),
    /// Change nickname modal dialogue.
    EditNickname(PreviousMenu),
    /// Asynchronous or synchronous world generation / loading screen.
    Loading(Option<WorldLoadTask>),
    /// Active 3D gameplay.
    Playing,
    /// In-game pause menu overlay.
    Paused,
    /// Achievement goals and their prerequisite tree.
    AchievementTree,
    /// Interactive Questbook menu.
    Questbook,
    /// Player inventory & crafting screen.
    Inventory,
    /// Chest container UI.
    Chest { pos: IVec3 },
    /// Furnace container UI.
    Furnace { pos: IVec3 },
    /// Interactive villager trading interface.
    VillagerTrade { mob_id: u32, selected_trade: usize },
    /// Player death screen with respawn and quit options.
    DeathScreen,
    /// Multiplayer server address / connection screen.
    MultiplayerMenu,
    /// Actively connecting to a multiplayer server.
    MultiplayerConnecting {
        server_addr: String,
        start_time_secs: f64,
        pending_connect: Option<crate::platform::net::PendingNetConnect>,
        stage_label: String,
        progress: Option<f32>,
        awaiting_initial_chunks_since: Option<f64>,
    },
    /// Interactive fullscreen WorldMap viewer.
    WorldMap,
    /// Server-driven script modal overlay (grid shop or NPC dialog).
    ScriptModal,
}

/// Camera perspective modes matching Minecraft F5 cycling.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CameraPerspective {
    /// Standard first-person view.
    FirstPerson,
    /// Third-person camera positioned behind player looking forward.
    ThirdPersonBack,
    /// Third-person camera positioned in front of player looking at player's face.
    ThirdPersonFront,
}

/// Unified input snapshot passed into `RustCraftApp::update_and_render`.
#[derive(Clone, Debug, Default)]
pub struct InputState {
    pub mouse_dx: f32,
    pub mouse_dy: f32,
    pub mouse_pos: Option<(f32, f32)>,
    pub mouse_left: bool,
    pub mouse_right: bool,
    pub mouse_middle: bool,
    pub mouse_4: bool,
    pub mouse_5: bool,
    pub mouse_extra: [bool; 4],
    pub scroll_delta: f32,
    pub window_size: Option<(usize, usize)>,
    pub keys_down: std::collections::HashSet<crate::core::controls::KeyCode>,

    pub key_w: bool,
    pub key_s: bool,
    pub key_a: bool,
    pub key_d: bool,
    pub key_space: bool,
    pub key_shift: bool,
    pub key_ctrl: bool,
    pub key_c: bool,
    pub key_v: bool,
    pub key_x: bool,
    pub key_escape: bool,
    pub key_p: bool,
    pub key_f: bool,
    pub key_e: bool,
    pub key_q: bool,
    pub key_g: bool,
    pub key_m: bool,
    pub key_f3: bool,
    pub key_f5: bool,
    pub key_enter: bool,
    pub key_up: bool,
    pub key_down: bool,
    pub key_left: bool,
    pub key_right: bool,
    pub key_n: bool,
    pub key_b: bool,
    pub key_u: bool,
    pub key_del: bool,
    pub key_backspace: bool,
    pub key_tab: bool,
    pub key_t: bool,
    pub key_slash: bool,
    pub key_digits: [bool; 10],
    pub typed_chars: Vec<char>,

    // Gamepad (analog axes & buttons)
    pub gp_left_stick_x: f32,
    pub gp_left_stick_y: f32,
    pub gp_right_stick_x: f32,
    pub gp_right_stick_y: f32,
    pub gp_left_trigger: f32,
    pub gp_right_trigger: f32,
    pub gp_btn_south: bool,
    pub gp_btn_east: bool,
    pub gp_btn_west: bool,
    pub gp_btn_north: bool,
    pub gp_btn_lb: bool,
    pub gp_btn_rb: bool,
    pub gp_btn_l3: bool,
    pub gp_btn_r3: bool,
    pub gp_btn_start: bool,
    pub gp_btn_select: bool,
    pub gp_dpad_up: bool,
    pub gp_dpad_down: bool,
    pub gp_dpad_left: bool,
    pub gp_dpad_right: bool,

    // One-shot edge events
    pub gp_south_just_pressed: bool,
    pub gp_east_just_pressed: bool,
    pub gp_west_just_pressed: bool,
    pub gp_north_just_pressed: bool,
    pub gp_lb_just_pressed: bool,
    pub gp_rb_just_pressed: bool,
    pub gp_l3_just_pressed: bool,
    pub gp_r3_just_pressed: bool,
    pub gp_start_just_pressed: bool,
    pub gp_select_just_pressed: bool,
    pub gp_dpad_up_just_pressed: bool,
    pub gp_dpad_down_just_pressed: bool,
    pub gp_dpad_left_just_pressed: bool,
    pub gp_dpad_right_just_pressed: bool,
    pub gp_menu_up: bool,
    pub gp_menu_down: bool,
    pub gp_menu_left: bool,
    pub gp_menu_right: bool,
    pub gp_right_trigger_just_pressed: bool,
    pub gp_left_trigger_just_pressed: bool,

    pub is_mouse_captured: bool,
    pub gp_connected: bool,
}

impl InputState {
    #[inline]
    pub fn is_key_down(&self, key: crate::core::controls::KeyCode) -> bool {
        self.keys_down.contains(&key)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RumbleRequest {
    pub strong: f32,
    pub weak: f32,
    pub duration_ms: u32,
}

#[derive(Default)]
pub struct AppOutput {
    pub request_capture_mouse: bool,
    pub request_release_mouse: bool,
    pub toggle_fullscreen: bool,
    pub quit_requested: bool,
    pub is_playing: bool,
    pub title: String,
    pub rumble_request: Option<RumbleRequest>,
    pub cursor_visible: Option<bool>,
    pub discord_activity: Option<super::DiscordActivitySnapshot>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FishingBobber {
    pub pos: Vec3,
    pub vel: Vec3,
    pub in_water: bool,
    pub bite_timer: f32,
    pub bite_window: f32,
    pub splash_timer: f32,
}

#[cfg(test)]
mod tests {
    use super::{compute_render_dimensions, HEIGHT, WIDTH};

    #[test]
    fn compute_render_dimensions_handles_all_aspect_ratios_and_orientations() {
        assert_eq!(compute_render_dimensions(0, 1080), (WIDTH, HEIGHT));
        assert_eq!(compute_render_dimensions(1080, 0), (WIDTH, HEIGHT));
        assert_eq!(compute_render_dimensions(960, 540), (960, 540));
        // 4:3
        assert_eq!(compute_render_dimensions(1024, 768), (720, 540));
        assert_eq!(compute_render_dimensions(800, 600), (720, 540));
        assert_eq!(compute_render_dimensions(640, 480), (640, 480));
        // 16:9, 19.5:9, 21:9
        assert_eq!(compute_render_dimensions(1920, 1080), (960, 540));
        assert_eq!(compute_render_dimensions(2340, 1080), (1170, 540));
        assert_eq!(compute_render_dimensions(2560, 1080), (1280, 540));
        // Portrait 9:16, 3:4 & Square 1:1
        assert_eq!(compute_render_dimensions(1080, 1920), (540, 960));
        assert_eq!(compute_render_dimensions(768, 1024), (540, 720));
        assert_eq!(compute_render_dimensions(1080, 1080), (540, 540));
    }
}
