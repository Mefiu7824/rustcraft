//! Główna klatka aktualizacji i renderowania (`update_and_render`, `update`, `resize`, obsługa toastów i zrzutów profilera).

use crate::features::audio::SoundtrackCategory;
use crate::features::blocks::BlockId;
use crate::features::net::NetworkEvent;
use crate::features::player::GameMode;

use super::{AppOutput, GameState, InputState, PreviousMenu, RustCraftApp};

pub(crate) const PAUSE_MUSIC_DUCK_GAIN: f32 = 0.35;

/// Resolves `(soundtrack_category, should_duck_music, is_gameplay_session)` for the current UI state.
/// Opening Settings/Controls from Pause keeps the active gameplay dimension soundtrack running
/// (never resetting to Menu music) while maintaining the Pause menu volume duck.
pub(crate) fn resolve_soundtrack_state(
    state: &GameState,
    gamemode: GameMode,
    has_active_session: bool,
) -> (SoundtrackCategory, bool, bool) {
    let gameplay_cat = match gamemode {
        GameMode::Creative | GameMode::Spectator => SoundtrackCategory::Creative,
        GameMode::Survival | GameMode::Adventure => SoundtrackCategory::Survival,
    };
    match state {
        GameState::Playing
        | GameState::AchievementTree
        | GameState::Questbook
        | GameState::Inventory
        | GameState::Chest { .. }
        | GameState::Furnace { .. }
        | GameState::VillagerTrade { .. }
        | GameState::DeathScreen
        | GameState::WorldMap
        | GameState::ScriptModal => (gameplay_cat, false, true),
        GameState::Paused => (gameplay_cat, true, true),
        GameState::Settings(prev)
        | GameState::ControlsRebind(prev)
        | GameState::EditNickname(prev) => {
            if *prev == PreviousMenu::Paused || has_active_session {
                (gameplay_cat, true, true)
            } else {
                (SoundtrackCategory::Menu, false, false)
            }
        }
        _ => (SoundtrackCategory::Menu, false, false),
    }
}

impl RustCraftApp {
    pub fn pixel_buffer(&self) -> &[u32] {
        self.renderer.pixel_buffer()
    }

    pub fn pixel_buffer_mut(&mut self) -> &mut [u32] {
        self.renderer.pixel_buffer_mut()
    }

    pub fn update(&mut self, dt: f32, input: &InputState) -> AppOutput {
        self.update_and_render(dt, input)
    }

    pub fn update_and_render(&mut self, dt: f32, input: &InputState) -> AppOutput {
        let mut bot_input = input.clone();
        if let Some(mut runner) = self.autotest.take() {
            runner.update(self, dt, &mut bot_input);
            self.autotest = Some(runner);
        }

        self.total_time += dt;
        if let Some((_, remaining, _)) = &mut self.multiplayer_toast {
            *remaining = (*remaining - dt).max(0.0);
            if *remaining == 0.0 {
                self.multiplayer_toast = None;
            }
        }
        if let Some((_, remaining)) = &mut self.achievement_toast {
            *remaining = (*remaining - dt).max(0.0);
            if *remaining == 0.0 {
                self.achievement_toast = self
                    .pending_achievement_toasts
                    .pop_front()
                    .map(|id| (id, 6.0));
            }
        }
        if let Some((_, remaining)) = &mut self.quest_toast {
            *remaining = (*remaining - dt).max(0.0);
            if *remaining == 0.0 {
                self.quest_toast = self.pending_quest_toasts.pop_front().map(|id| (id, 5.5));
            }
        }
        self.renderer.total_time = self.total_time;
        self.renderer.chunk_anim = self.settings.chunk_anim;
        self.renderer.portal_fx = self.settings.portal_fx;
        self.hand_animation = (self.hand_animation - dt * 3.5).max(0.0);
        self.profiler_copied_timer = (self.profiler_copied_timer - dt).max(0.0);
        self.controls.update(&bot_input);

        let mut out = AppOutput {
            request_capture_mouse: false,
            request_release_mouse: false,
            toggle_fullscreen: false,
            quit_requested: false,
            is_playing: matches!(self.state, GameState::Playing),
            title: String::new(),
            rumble_request: None,
            cursor_visible: None,
            discord_activity: None,
        };

        let mouse_moved = match (bot_input.mouse_pos, self.last_mouse_pos) {
            (Some((mx, my)), Some((lx, ly))) => (mx - lx).abs() > 1.5 || (my - ly).abs() > 1.5,
            (Some(_), None) => true,
            _ => false,
        };
        self.last_mouse_pos = bot_input.mouse_pos;

        let kb_mouse_activity = mouse_moved
            || bot_input.mouse_left
            || bot_input.mouse_right
            || bot_input.mouse_dx.abs() > 1.0
            || bot_input.mouse_dy.abs() > 1.0
            || bot_input.scroll_delta.abs() > 0.1
            || bot_input.key_w
            || bot_input.key_s
            || bot_input.key_a
            || bot_input.key_d
            || bot_input.key_space
            || bot_input.key_shift
            || bot_input.key_ctrl
            || bot_input.key_escape
            || bot_input.key_e
            || bot_input.key_q
            || bot_input.key_enter
            || bot_input.key_up
            || bot_input.key_down
            || bot_input.key_left
            || bot_input.key_right
            || !bot_input.typed_chars.is_empty();

        let gp_stick_moved = bot_input.gp_left_stick_x.abs() > 0.25
            || bot_input.gp_left_stick_y.abs() > 0.25
            || bot_input.gp_right_stick_x.abs() > 0.25
            || bot_input.gp_right_stick_y.abs() > 0.25
            || bot_input.gp_left_trigger > 0.25
            || bot_input.gp_right_trigger > 0.25;

        let gp_activity = bot_input.gp_connected
            && (gp_stick_moved
                || bot_input.gp_btn_south
                || bot_input.gp_btn_east
                || bot_input.gp_btn_west
                || bot_input.gp_btn_north
                || bot_input.gp_btn_lb
                || bot_input.gp_btn_rb
                || bot_input.gp_btn_l3
                || bot_input.gp_btn_r3
                || bot_input.gp_btn_start
                || bot_input.gp_btn_select
                || bot_input.gp_dpad_up
                || bot_input.gp_dpad_down
                || bot_input.gp_dpad_left
                || bot_input.gp_dpad_right
                || bot_input.gp_south_just_pressed
                || bot_input.gp_east_just_pressed
                || bot_input.gp_west_just_pressed
                || bot_input.gp_north_just_pressed
                || bot_input.gp_lb_just_pressed
                || bot_input.gp_rb_just_pressed
                || bot_input.gp_l3_just_pressed
                || bot_input.gp_r3_just_pressed
                || bot_input.gp_start_just_pressed
                || bot_input.gp_select_just_pressed
                || bot_input.gp_dpad_up_just_pressed
                || bot_input.gp_dpad_down_just_pressed
                || bot_input.gp_dpad_left_just_pressed
                || bot_input.gp_dpad_right_just_pressed
                || bot_input.gp_menu_up
                || bot_input.gp_menu_down
                || bot_input.gp_menu_left
                || bot_input.gp_menu_right
                || bot_input.gp_right_trigger_just_pressed
                || bot_input.gp_left_trigger_just_pressed);

        if gp_activity {
            self.is_gamepad_active = true;
        } else if kb_mouse_activity || !bot_input.gp_connected {
            self.is_gamepad_active = false;
        }

        self.prepare_gamepad_ui_input(dt, &mut bot_input, mouse_moved);
        let input = &bot_input;
        let was_container = matches!(
            self.state,
            GameState::Inventory | GameState::Chest { .. } | GameState::Furnace { .. }
        );

        if !matches!(self.state, GameState::ControlsRebind(_))
            && self
                .controls
                .is_just_pressed(crate::core::controls::Action::ToggleFullscreen)
        {
            out.toggle_fullscreen = true;
            self.settings.fullscreen = !self.settings.fullscreen;
            crate::log_info!(
                "WINDOW",
                "Toggled fullscreen to {} (ToggleFullscreen)",
                self.settings.fullscreen
            );
        }

        let showing_logo = self.update_and_render_dev_logo(dt, input);
        let mut ticked_mp_menu = false;
        if !showing_logo {
            if self.uses_live_3d_scene() {
                self.script_hud.update(dt);
            }
            if self.is_live_multiplayer_menu_state() {
                self.tick_multiplayer_in_menu(dt, &mut out);
                ticked_mp_menu = true;
            }
            match self.state {
                GameState::MainMenu => self.update_and_render_main_menu(input, mouse_moved, &mut out),
                GameState::MultiplayerMenu => {
                    self.update_and_render_multiplayer_menu(dt, input, &mut out)
                }
                GameState::EditNickname(prev) => {
                    self.update_and_render_nickname_dialog(input, prev, &mut out)
                }
                GameState::MultiplayerConnecting { .. } => {
                    self.update_and_render_multiplayer_connecting(dt, input, &mut out)
                }
                GameState::SaveSelect => {
                    self.update_and_render_save_select(dt, input, mouse_moved, &mut out)
                }
                GameState::CreateWorld => {
                    self.update_and_render_create_world(input, mouse_moved, &mut out)
                }
                GameState::Settings(prev) => {
                    self.update_and_render_settings(input, prev, mouse_moved, &mut out)
                }
                GameState::ControlsRebind(prev) => {
                    self.update_and_render_controls_rebind(prev, dt, input, mouse_moved, &mut out)
                }
                GameState::Loading(ref task_opt) => {
                    let is_sync = task_opt.is_none();
                    let snapshot = task_opt.as_ref().map(|task| task.progress.snapshot());
                    let res = task_opt.as_ref().and_then(|task| task.rx.try_recv().ok());
                    self.update_and_render_loading(res, is_sync, snapshot, &mut out);
                }
                GameState::Playing => self.update_and_render_playing(dt, input, &mut out),
                GameState::Paused => {
                    self.update_and_render_paused(dt, input, mouse_moved, &mut out)
                }
                GameState::AchievementTree => {
                    self.update_and_render_achievement_tree(input, &mut out)
                }
                GameState::Questbook => self.update_and_render_questbook(input, &mut out),
                GameState::Inventory => {
                    self.update_and_render_inventory(dt, input, mouse_moved, &mut out)
                }
                GameState::Chest { pos } => {
                    self.update_and_render_chest(dt, input, pos, &mut out)
                }
                GameState::Furnace { pos } => {
                    self.update_and_render_furnace(dt, input, pos, &mut out)
                }
                GameState::VillagerTrade {
                    mob_id,
                    selected_trade,
                } => self.update_and_render_villager_trade(
                    dt,
                    input,
                    mob_id,
                    selected_trade,
                    &mut out,
                ),
                GameState::DeathScreen => {
                    self.update_and_render_death_screen(input, mouse_moved, &mut out)
                }
                GameState::WorldMap => {
                    self.update_and_render_worldmap(dt, input, mouse_moved, &mut out)
                }
                GameState::ScriptModal => {
                    self.update_and_render_script_modal(input, &mut out)
                }
            }
        }

        if !was_container
            && matches!(
                self.state,
                GameState::Inventory | GameState::Chest { .. } | GameState::Furnace { .. }
            )
        {
            self.center_gamepad_cursor_for_container();
        }

        if matches!(
            self.state,
            GameState::Inventory
                | GameState::Chest { .. }
                | GameState::Furnace { .. }
                | GameState::VillagerTrade { .. }
                | GameState::ScriptModal
        ) {
            if let Some(session) = &mut self.local_session {
                let events = session.tick(dt);
                self.apply_local_session_events(events, &mut out);
            } else if !ticked_mp_menu {
                if let Some((events, local_id)) = self
                    .net_client
                    .as_mut()
                    .filter(|client| client.is_connected)
                    .map(|client| (client.update(dt), client.local_id))
                {
                    let mut pending = std::mem::take(&mut self.pending_network_events);
                    pending.extend(events);
                    self.process_network_events(pending, local_id, &mut out);
                }
            }
        } else if !ticked_mp_menu
            && !matches!(
                self.state,
                GameState::Playing | GameState::MultiplayerConnecting { .. }
            )
        {
            let events = self
                .net_client
                .as_mut()
                .filter(|client| client.is_connected)
                .map(|client| client.update(dt));
            if let Some(events) = events {
                if let Some(reason) = events.iter().find_map(|event| match event {
                    NetworkEvent::Disconnected { reason } => Some(reason.clone()),
                    _ => None,
                }) {
                    self.handle_multiplayer_disconnect(reason);
                    out.request_release_mouse = true;
                } else {
                    self.pending_network_events.extend(events);
                }
            }
        }

        let (soundtrack_category, should_duck_music, is_gameplay_soundtrack) =
            resolve_soundtrack_state(
                &self.state,
                self.player.gamemode,
                self.has_active_world_session(),
            );

        let target_duck = if should_duck_music {
            PAUSE_MUSIC_DUCK_GAIN
        } else {
            1.0
        };
        let duck_step = (dt.clamp(0.0, 0.1) * 4.5).clamp(0.0, 1.0);
        if (self.music_pause_duck_gain - target_duck).abs() <= duck_step {
            self.music_pause_duck_gain = target_duck;
        } else if self.music_pause_duck_gain < target_duck {
            self.music_pause_duck_gain += duck_step;
        } else {
            self.music_pause_duck_gain -= duck_step;
        }
        let effective_music_vol =
            (self.settings.music_volume * self.music_pause_duck_gain).clamp(0.0, 1.0);
        if (effective_music_vol - self.last_applied_music_vol).abs() > 0.002 {
            self.audio.set_music_volume(effective_music_vol);
            self.last_applied_music_vol = effective_music_vol;
        }

        let soundtrack_biome = if is_gameplay_soundtrack
            && self.world.active_dimension == crate::world::DimensionId::Overworld
        {
            let p = self.camera.position.floor_to_ivec();
            Some(self.world.get_biome_at(p.x, p.z))
        } else {
            None
        };
        self.soundtrack.set_current_biome(soundtrack_biome);

        self.soundtrack.update_for_dimension(
            dt,
            soundtrack_category,
            self.world.active_dimension,
            &mut self.audio,
            self.settings.music_volume,
            self.settings.mute_audio,
        );

        self.record_prev_inputs(input);

        out.title = format!(
            "RustCraft {} [{} renderer] - {} FPS - block: {}{}{}",
            crate::core::build_info::VERSION,
            self.renderer.backend_name(),
            self.fps_display,
            BlockId::from_u8(self.renderer.selected_block()).display_name(),
            if self.fly_mode { " - [FLYING]" } else { "" },
            if !self.is_multiplayer
                && !self.is_hosting_multiplayer
                && matches!(
                    self.state,
                    GameState::Paused | GameState::AchievementTree | GameState::Questbook
                )
            {
                " - [PAUSED]"
            } else {
                ""
            }
        );

        self.render_gamepad_software_cursor();
        self.render_post_frame_overlays(dt);
        self.handle_profiler_screenshot();

        out.is_playing = matches!(self.state, GameState::Playing) && !self.chat.is_open;
        out.rumble_request = self.pending_rumble.take();
        if !input.is_mouse_captured && !matches!(self.state, GameState::Playing) {
            out.cursor_visible = Some(!self.is_gamepad_active);
        }
        out.discord_activity = self.poll_discord_presence(dt);

        out
    }

    fn record_prev_inputs(&mut self, input: &InputState) {
        self.prev_left_down = input.mouse_left;
        self.prev_right_down = input.mouse_right;
        self.prev_middle_down = input.mouse_middle;
        self.prev_escape_down = input.key_escape;
        self.prev_p_down = input.key_p;
        self.prev_e_down = input.key_e;
        self.prev_f_down = input.key_f;
        self.prev_q_down = input.key_q;
        self.prev_m_down = input.key_m;
        self.prev_g_down = input.key_g;
        self.prev_f5_down = input.key_f5;
        self.prev_f3_down = self
            .controls
            .is_active(crate::core::controls::Action::ToggleDebug);
        self.prev_enter_down = input.key_enter;
        self.prev_up_arrow_down = input.key_up;
        self.prev_down_arrow_down = input.key_down;
        self.prev_left_arrow_down = input.key_left;
        self.prev_right_arrow_down = input.key_right;
        self.prev_n_down = input.key_n;
        self.prev_del_down = input.key_del;
        self.prev_backspace_down = input.key_backspace;
        self.prev_tab_down = input.key_tab;
        self.prev_a_down = input.key_a;
        self.prev_c_down = input.key_c;
        self.prev_v_down = input.key_v;
        self.prev_x_down = input.key_x;
        self.prev_key_digits = input.key_digits;
        self.prev_t_down = input.key_t;
        self.prev_slash_down = input.key_slash;
        self.prev_b_down = input.key_b;
        self.prev_u_down = input.key_u;
        self.prev_space_down = input.key_space;
    }

    /// Returns true when the current game state renders the live 3D world (Playing or in-game menu overlay).
    pub fn uses_live_3d_scene(&self) -> bool {
        self.dev_logo.is_none()
            && matches!(
                self.state,
                GameState::Playing
                    | GameState::Paused
                    | GameState::AchievementTree
                    | GameState::Questbook
                    | GameState::Inventory
                    | GameState::Chest { .. }
                    | GameState::Furnace { .. }
                    | GameState::VillagerTrade { .. }
                    | GameState::DeathScreen
                    | GameState::ScriptModal
                    | GameState::Settings(PreviousMenu::Paused)
            )
    }

    #[inline]
    pub fn needs_profiler_screenshot(&self) -> bool {
        self.profiler_server
            .as_ref()
            .is_some_and(|s| s.is_screenshot_requested())
    }

    /// Encodes and delivers a requested profiler screenshot from an `XRGB` pixel buffer of `(w, h)`.
    pub fn submit_profiler_screenshot_sized(&self, xrgb_pixels: &[u32], width: usize, height: usize) {
        let Some(ref server) = self.profiler_server else {
            return;
        };
        if !server.is_screenshot_requested() {
            return;
        }
        let bmp_bytes = crate::core::profiler_server::encode_bmp(xrgb_pixels, width, height);
        let bpos = self.camera.position.floor_to_ivec();
        let biome = self.world.biome_name_at(bpos.x, bpos.z).to_string();
        let game_state_str = match &self.state {
            GameState::MainMenu => "Main Menu",
            GameState::SaveSelect => "Save Select",
            GameState::CreateWorld => "Create World",
            GameState::Settings(_) => "Settings",
            GameState::ControlsRebind(_) => "Controls Rebind",
            GameState::EditNickname(_) => "Change Nickname",
            GameState::Loading(_) => "Loading",
            GameState::Playing => "Playing",
            GameState::Paused => "Paused",
            GameState::AchievementTree => "Achievement Tree",
            GameState::Questbook => "Questbook",
            GameState::Inventory => "Inventory",
            GameState::Chest { .. } => "Chest",
            GameState::Furnace { .. } => "Furnace",
            GameState::VillagerTrade { .. } => "Villager Trade",
            GameState::DeathScreen => "Death Screen",
            GameState::WorldMap => "World Map",
            GameState::ScriptModal => "Script Modal",
            GameState::MultiplayerMenu => "Multiplayer Menu",
            GameState::MultiplayerConnecting { .. } => "Multiplayer Connecting",
        };
        let now_ms = crate::platform::system::unix_timestamp_millis();

        server.set_screenshot(crate::core::profiler_server::ScreenshotData {
            bmp_bytes,
            width,
            height,
            timestamp_ms: now_ms,
            fps: self.profiler.fps.max(self.fps_display),
            player_pos: [
                self.camera.position.x,
                self.camera.position.y,
                self.camera.position.z,
            ],
            biome,
            game_state: game_state_str.to_string(),
            gamemode: self.player.gamemode.name().to_string(),
        });
    }

    /// Encodes and delivers a requested profiler screenshot from an `XRGB` pixel buffer.
    pub fn submit_profiler_screenshot(&self, xrgb_pixels: &[u32]) {
        self.submit_profiler_screenshot_sized(xrgb_pixels, self.width, self.height);
    }

    fn handle_profiler_screenshot(&self) {
        if self.direct_gpu_3d && self.uses_live_3d_scene() {
            return;
        }
        self.submit_profiler_screenshot(self.renderer.pixel_buffer());
    }

    fn render_post_frame_overlays(&mut self, dt: f32) {
        if let Some(ref runner) = self.autotest {
            runner.render_overlay(self.renderer.pixel_buffer_mut(), self.width, self.height);
        }

        if self.menu_fade_timer > 0.0 {
            self.menu_fade_timer = (self.menu_fade_timer - dt.min(0.05)).max(0.0);
            let a = (self.menu_fade_timer / crate::ui::dev_logo::MENU_FADE_IN).clamp(0.0, 1.0);
            crate::ui::fill_rect_alpha(
                self.renderer.pixel_buffer_mut(),
                self.width,
                self.height,
                0,
                0,
                self.width as i32,
                self.height as i32,
                0,
                a,
            );
        }

        let is_paused = matches!(
            self.state,
            GameState::Paused | GameState::AchievementTree | GameState::Questbook
        );
        if self.settings.show_music_toast {
            self.soundtrack.draw_toast(
                self.renderer.pixel_buffer_mut(),
                self.width,
                self.height,
                is_paused,
                &self.audio,
            );
        }
        if let Some((message, _, is_error)) = &self.multiplayer_toast {
            crate::ui::draw_multiplayer_toast(
                self.renderer.pixel_buffer_mut(),
                self.width,
                self.height,
                message,
                *is_error,
            );
        }
        if let Some((id, _)) = self.achievement_toast {
            crate::ui::draw_achievement_toast(
                self.renderer.pixel_buffer_mut(),
                self.width,
                self.height,
                crate::core::i18n::t(id.name_key()),
                crate::core::i18n::t(id.description_key()),
                Some(id.icon_block()),
            );
        }
        if let Some((quest_idx, _)) = self.quest_toast {
            let key_hint = self.questbook_key_hint();
            crate::ui::draw_quest_toast(
                self.renderer.pixel_buffer_mut(),
                self.width,
                self.height,
                quest_idx,
                key_hint,
            );
        }
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        if width == 0 || height == 0 || (self.width == width && self.height == height) {
            return;
        }
        self.width = width;
        self.height = height;
        self.renderer.resize(width, height);

        self.main_menu_rects = self.renderer.main_menu_button_rects();
        self.main_menu_nick_rect = self.renderer.main_menu_nickname_rect();
        self.nickname_dialog_rects = self.renderer.nickname_dialog_rects();
        self.multiplayer_menu_rects = self.renderer.multiplayer_menu_rects();
        self.save_card_rects = self.renderer.save_card_rects();
        self.save_btn_rects = self.renderer.save_bottom_button_rects();
        self.create_world_rects = self.renderer.create_world_rects();
        self.settings_tab_rects = self.renderer.settings_tab_rects();
        self.settings_rects = self.renderer.settings_graphics_rects();
        self.settings_audio_rects = self.renderer.settings_audio_rects();
        self.settings_controls_rects = self.renderer.settings_controls_rects();
        self.settings_debug_rects = self.renderer.settings_debug_rects();
        self.settings_skins_rects = self.renderer.settings_skins_rects();
        self.pause_menu_rects = self.renderer.pause_menu_button_rects();
        self.death_screen_rects = self.renderer.death_screen_button_rects();

        let aspect = width as f32 / height as f32;
        self.last_aspect = aspect;
        self.proj_matrix = self.camera.projection_matrix(aspect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_and_paused_settings_keep_gameplay_music_and_duck_instead_of_resetting() {
        assert_eq!(
            resolve_soundtrack_state(&GameState::Playing, GameMode::Survival, true),
            (SoundtrackCategory::Survival, false, true)
        );
        assert_eq!(
            resolve_soundtrack_state(&GameState::Paused, GameMode::Survival, true),
            (SoundtrackCategory::Survival, true, true)
        );
        assert_eq!(
            resolve_soundtrack_state(
                &GameState::Settings(PreviousMenu::Paused),
                GameMode::Survival,
                true,
            ),
            (SoundtrackCategory::Survival, true, true)
        );
        assert_eq!(
            resolve_soundtrack_state(
                &GameState::ControlsRebind(PreviousMenu::Settings),
                GameMode::Creative,
                true,
            ),
            (SoundtrackCategory::Creative, true, true)
        );
        assert_eq!(
            resolve_soundtrack_state(
                &GameState::Settings(PreviousMenu::MainMenu),
                GameMode::Survival,
                false,
            ),
            (SoundtrackCategory::Menu, false, false)
        );
        assert_eq!(
            resolve_soundtrack_state(&GameState::MainMenu, GameMode::Survival, false),
            (SoundtrackCategory::Menu, false, false)
        );
    }
}
