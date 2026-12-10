//! Ekran pauzy i ekran ładowania świata (`update_and_render_loading`, `update_and_render_paused`).

use super::find_hovered_rect;
use crate::app::{
    AppOutput, GameState, InputState, LoadingProgressSnapshot, PreviousMenu, RustCraftApp,
    WorldLoadResult,
};
use crate::core::controls::Action;
use crate::core::i18n::t;
use crate::core::profiler::FrameProfiler;
use crate::features::world::get_save_metadata;

impl RustCraftApp {
    /// Releases held gameplay toggles/actions (sprint, crouch, shield block, mining) so they
    /// never stick when pausing or resuming. Preserves momentum/knockback when multiplayer
    /// simulation keeps running while paused (`pause-should-stop-player=false`).
    pub(crate) fn clear_held_gameplay_inputs(&mut self) {
        self.sprint_toggled = false;
        self.sprint_double_tap_active = false;
        self.sprint_double_tap_timer = 0.0;
        self.crouch_toggled = false;
        self.prev_sneak_btn = false;
        self.prev_sprint_btn = false;
        self.jump_double_tap_timer = 0.0;
        self.player.is_blocking = false;
        if self.break_target.is_some() {
            self.send_session_stop_mining();
        }
        self.break_target = None;
        self.break_progress = 0.0;
        self.dig_sound_timer = 0.0;
        self.creative_break_cooldown = 0.0;
        if !self.is_multiplayer || self.server_pause_should_stop_player {
            self.horiz_velocity = crate::core::math::Vec3::zero();
            self.fly_velocity = crate::core::math::Vec3::zero();
        }
    }

    /// Transitions from active gameplay into the pause menu when the host platform loses focus or pointer lock.
    pub fn pause_from_platform(&mut self) {
        if !matches!(self.state, GameState::Playing) || self.chat.is_open {
            return;
        }
        if !self.direct_gpu_3d {
            self.last_clean_thumbnail = Some(crate::world::storage::capture_thumbnail(
                self.renderer.pixel_buffer(),
                self.width,
                self.height,
            ));
        } else {
            self.thumbnail_capture_requested = true;
        }
        self.state = GameState::Paused;
        self.clear_held_gameplay_inputs();
        crate::log_info!("STATE", "Game paused by platform unlock/blur");
    }

    pub(crate) fn update_and_render_loading(
        &mut self,
        result: Option<WorldLoadResult>,
        is_sync: bool,
        snapshot: Option<LoadingProgressSnapshot>,
        out: &mut AppOutput,
    ) {
        let fallback_title = t("loading.title_load");
        let fallback_stage = t("loading.stage_generating_world");
        let (title, subtitle, stage, detail, progress) = if let Some(ref snap) = snapshot {
            (
                if snap.title.is_empty() {
                    fallback_title
                } else {
                    snap.title.as_str()
                },
                snap.subtitle.as_str(),
                if snap.stage.is_empty() {
                    fallback_stage
                } else {
                    snap.stage.as_str()
                },
                snap.detail.as_str(),
                snap.progress,
            )
        } else {
            (fallback_title, "", fallback_stage, "", None)
        };
        self.renderer.draw_loading_screen(&crate::ui::LoadingScreenParams {
            title,
            subtitle,
            stage,
            detail,
            progress,
            time_sec: self.total_time,
            cancellable: false,
        });

        if is_sync {
            self.state = GameState::Playing;
            out.request_capture_mouse = true;
            return;
        }

        if let Some(result) = result {
            match result {
                WorldLoadResult::PreparedLocal {
                    session,
                    thin_world,
                    player,
                    start_pos,
                    achievements,
                    quests,
                    waypoints,
                } => {
                    self.player = player;
                    self.achievements = achievements;
                    self.achievement_toast = None;
                    self.pending_achievement_toasts.clear();
                    self.quests = quests;
                    self.quest_toast = None;
                    self.pending_quest_toasts.clear();
                    self.seed = thin_world.seed;
                    self.minimap.waypoints = waypoints;
                    self.install_prepared_local_session(*session, thin_world, start_pos);
                    self.state = GameState::Playing;
                    out.request_capture_mouse = true;
                    crate::log_info!(
                        "STATE",
                        "Entered world '{}' (seed: {}, mode: {:?}) at position ({:.1}, {:.1}, {:.1})",
                        self.world.name,
                        self.world.seed,
                        self.player.gamemode,
                        start_pos.x,
                        start_pos.y,
                        start_pos.z
                    );
                }
                WorldLoadResult::Success(loaded_world, loaded_pos) => {
                    self.load_achievements_for_slot(self.save_slot);
                    self.load_quests_for_slot(self.save_slot);
                    self.player.gamemode = loaded_world.gamemode;
                    self.permission_level = 4;
                    self.allow_fly = loaded_world.gamemode.can_fly_by_default();
                    self.fly_mode = loaded_world.gamemode.is_spectator();
                    if let Some(ref saved) = loaded_world.saved_player {
                        self.player.apply_saved_state(saved);
                    } else {
                        self.player.reset(loaded_world.gamemode);
                    }
                    let start_pos = loaded_pos.unwrap_or(loaded_world.player_position);
                    self.enter_local_server_world(loaded_world, start_pos);
                    self.minimap.waypoints =
                        crate::ui::minimap::load_waypoints(self.save_slot, self.world.seed);
                    self.state = GameState::Playing;
                    out.request_capture_mouse = true;
                    crate::log_info!(
                        "STATE",
                        "Entered world '{}' (seed: {}, mode: {:?}) at position ({:.1}, {:.1}, {:.1})",
                        self.world.name,
                        self.world.seed,
                        self.player.gamemode,
                        start_pos.x,
                        start_pos.y,
                        start_pos.z
                    );
                }
                WorldLoadResult::Error(e) => {
                    eprintln!("Failed to load world: {e}");
                    crate::log_error!(
                        "STATE",
                        "Failed to load world: {}, returning to Main Menu",
                        e
                    );
                    self.show_multiplayer_toast(format!("Failed to load world: {e}"), true);
                    self.state = GameState::MainMenu;
                }
            }
        }
    }

    pub(crate) fn update_and_render_paused(
        &mut self,
        dt: f32,
        input: &InputState,
        mouse_moved: bool,
        out: &mut AppOutput,
    ) {
        let mouse_pos = input.mouse_pos;
        let left_down = input.mouse_left;
        let q_down = input.key_q;
        let m_down = input.key_m;
        let enter_down = input.key_enter;
        let up_arrow_down = input.key_up;
        let down_arrow_down = input.key_down;

        let t_fov = 1.0 - (-8.0 * dt).exp();
        self.camera.fov_y += ((self.settings.fov_deg as f32).to_radians() - self.camera.fov_y) * t_fov;
        let aspect = self.width as f32 / self.height as f32;
        if (self.camera.fov_y - self.last_fov).abs() > 1e-4
            || (aspect - self.last_aspect).abs() > 1e-4
        {
            self.proj_matrix = self.camera.projection_matrix(aspect);
            self.last_fov = self.camera.fov_y;
            self.last_aspect = aspect;
        }

        let mouse_hovered_btn = if self.is_gamepad_active && !mouse_moved {
            None
        } else {
            find_hovered_rect(mouse_pos, &self.pause_menu_rects)
        };

        let mut hovered_idx = self.pause_hovered_btn;
        if let Some(btn) = mouse_hovered_btn {
            hovered_idx = Some(btn);
            self.pause_hovered_btn = Some(btn);
        } else if !self.is_gamepad_active && mouse_pos.is_some() {
            hovered_idx = None;
        }

        if input.gp_dpad_up_just_pressed
            || input.gp_menu_up
            || (up_arrow_down && !self.prev_up_arrow_down)
        {
            let next = match self.pause_hovered_btn {
                Some(0) | None => 6,
                Some(i) => i - 1,
            };
            self.pause_hovered_btn = Some(next);
            hovered_idx = Some(next);
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.5, 1.15);
        }
        if input.gp_dpad_down_just_pressed
            || input.gp_menu_down
            || (down_arrow_down && !self.prev_down_arrow_down)
        {
            let next = match self.pause_hovered_btn {
                Some(6) | None => 0,
                Some(i) => i + 1,
            };
            self.pause_hovered_btn = Some(next);
            hovered_idx = Some(next);
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.5, 1.15);
        }

        let click_pause_btn = if left_down && !self.prev_left_down {
            mouse_hovered_btn
        } else if input.gp_south_just_pressed || (enter_down && !self.prev_enter_down) {
            hovered_idx
        } else {
            None
        };

        if let Some(btn) = click_pause_btn {
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            match btn {
                0 => {
                    self.state = GameState::Playing;
                    out.request_capture_mouse = true;
                    crate::log_info!("STATE", "Resumed game from Pause Menu");
                }
                1 => {
                    self.settings_hovered_opt = Some(0);
                    self.state = GameState::Settings(PreviousMenu::Paused);
                    crate::log_info!("MENU", "Opened Settings from Pause Menu");
                }
                2 => {
                    if self.can_fly() {
                        self.fly_mode = !self.fly_mode;
                        self.vertical_velocity = 0.0;
                        crate::log_info!("GAMEPLAY", "Toggled Fly Mode: {}", self.fly_mode);
                    } else {
                        self.chat.add_info("Flight is disabled in Survival mode.");
                        self.show_multiplayer_toast("Flight is disabled in Survival mode", true);
                    }
                }
                3 => {
                    if self.is_hosting_multiplayer {
                        if let Some(client) = &mut self.net_client {
                            client.disconnect();
                        }
                        self.stop_host_multiplayer();
                        self.is_multiplayer = false;
                        self.server_pause_should_stop_player = false;
                        self.server_enable_villager_trading = true;
                        self.server_spawn_protection = 0;
                        self.server_world_spawn_xz = (8, 8);
                        self.server_world_border = crate::core::WorldBorder::default();
                        self.server_nametag_distance = 100.0;
                        self.server_show_player_health = false;
                        self.multiplayer_is_connecting = false;
                        self.pending_network_events.clear();
                        let placeholder =
                            crate::world::World::new_client(self.world.active_dimension);
                        let extracted = std::mem::replace(&mut self.world, placeholder);
                        let cur_pos = self.camera.position;
                        self.enter_local_server_world(extracted, cur_pos);
                        self.multiplayer_status =
                            Some("Stopped hosting multiplayer session".to_string());
                        self.show_multiplayer_toast("Stopped hosting multiplayer session", false);
                        self.chat
                            .add_info("[Server] Stopped hosting multiplayer session.");
                        crate::log_info!(
                            "NETWORK",
                            "Stopped hosting multiplayer session from Pause Menu"
                        );
                    } else if !self.is_multiplayer {
                        if let Err(error) = self.start_host_multiplayer() {
                            self.multiplayer_status = Some(error.clone());
                            self.show_multiplayer_toast(error, true);
                        }
                    }
                }
                4 => {
                    self.state = GameState::AchievementTree;
                    crate::log_info!("MENU", "Opened Achievement Tree from Pause Menu");
                }
                5 => {
                    if self.is_multiplayer {
                        if let Some(client) = &mut self.net_client {
                            client.disconnect();
                        }
                        self.net_client = None;
                        self.is_multiplayer = false;
                        self.server_pause_should_stop_player = false;
                        self.server_enable_villager_trading = true;
                        self.server_spawn_protection = 0;
                        self.server_world_spawn_xz = (8, 8);
                        self.server_world_border = crate::core::WorldBorder::default();
                        self.server_nametag_distance = 100.0;
                        self.server_show_player_health = false;
                        self.permission_level = 4;
                        self.allow_fly = false;
                        self.stop_host_multiplayer();
                        self.pending_network_events.clear();
                        self.remote_break_progress.clear();
                        self.remote_player_skins.clear();
                    }
                    let _ = self.save_world_progress();
                    self.local_session = None;
                    self.reset_script_client_state();
                    crate::ui::minimap::save_waypoints(
                        self.save_slot,
                        self.world.seed,
                        &self.minimap.waypoints,
                    );
                    self.save_metadata_cache =
                        std::array::from_fn(|idx| get_save_metadata(idx as u8 + 1));
                    self.state = GameState::MainMenu;
                    out.request_release_mouse = true;
                    crate::log_info!("STATE", "Saved world and returned to Main Menu");
                }
                6 => {
                    // DLACZEGO: On WASM, the browser shows a quit confirmation modal first;
                    // tearing down `local_session` before confirmation would break Resume if cancelled.
                    if crate::platform::capabilities().is_wasm {
                        out.quit_requested = true;
                        crate::log_info!("STATE", "Requested WebAssembly exit confirmation");
                    } else {
                        let _ = self.save_world_progress();
                        self.local_session = None;
                        crate::ui::minimap::save_waypoints(
                            self.save_slot,
                            self.world.seed,
                            &self.minimap.waypoints,
                        );
                        let _ = self.settings.save();
                        out.quit_requested = true;
                        crate::log_info!("STATE", "Saved world and requested application exit");
                    }
                }
                _ => {}
            }
        }

        if self.controls.is_just_pressed(Action::Pause)
            || input.gp_east_just_pressed
            || input.gp_start_just_pressed
        {
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            self.state = GameState::Playing;
            out.request_capture_mouse = true;
            crate::log_info!("STATE", "Resumed game via Pause/Back shortcut");
        }
        if q_down && !self.prev_q_down {
            if crate::platform::capabilities().is_wasm {
                out.quit_requested = true;
                crate::log_info!("STATE", "Requested WebAssembly exit confirmation via Q shortcut");
            } else {
                let _ = self.save_world_progress();
                crate::ui::minimap::save_waypoints(
                    self.save_slot,
                    self.world.seed,
                    &self.minimap.waypoints,
                );
                let _ = self.settings.save();
                out.quit_requested = true;
                crate::log_info!("STATE", "Saved and requested exit via Q shortcut");
            }
        }
        if m_down && !self.prev_m_down {
            if self.is_multiplayer {
                if let Some(client) = &mut self.net_client {
                    client.disconnect();
                }
                self.net_client = None;
                self.is_multiplayer = false;
                self.server_pause_should_stop_player = false;
                self.server_enable_villager_trading = true;
                self.server_spawn_protection = 0;
                self.server_world_spawn_xz = (8, 8);
                self.server_world_border = crate::core::WorldBorder::default();
                self.server_nametag_distance = 100.0;
                self.server_show_player_health = false;
                self.permission_level = 4;
                self.allow_fly = false;
                self.stop_host_multiplayer();
                self.pending_network_events.clear();
                self.remote_break_progress.clear();
                self.remote_player_skins.clear();
            }
            let _ = self.save_world_progress();
            self.local_session = None;
            self.reset_script_client_state();
            crate::ui::minimap::save_waypoints(
                self.save_slot,
                self.world.seed,
                &self.minimap.waypoints,
            );
            self.save_metadata_cache = std::array::from_fn(|idx| get_save_metadata(idx as u8 + 1));
            self.state = GameState::MainMenu;
            out.request_release_mouse = true;
            crate::log_info!("STATE", "Saved and returned to Main Menu via shortcut");
        }

        self.renderer.fog_enabled = self.settings.fog;
        self.render_menu_world_backdrop();
        self.renderer.draw_pause_menu(
            self.fly_mode,
            hovered_idx,
            self.is_gamepad_active,
            !self.is_multiplayer || self.is_hosting_multiplayer,
            self.is_hosting_multiplayer,
            self.multiplayer_status.as_deref(),
        );

        if !crate::platform::capabilities().uses_hardware_gxm {
            if let Some(ref server) = self.profiler_server {
                let mut cur_profiler = FrameProfiler::default();
                cur_profiler.fps = (1.0 / dt.max(0.001)).round() as u32;
                let snap = self.build_profiler_snapshot(&cur_profiler);
                server.update_snapshot(snap);
            }
        }
    }
}
