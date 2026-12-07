use super::{find_hovered_rect, point_in_rect};
use crate::app::{AppOutput, GameState, InputState, PreviousMenu, RustCraftApp, MAX_SAVE_SLOTS};
use crate::ui::VISIBLE_SAVE_ROWS;

impl RustCraftApp {
    /// Renders the startup developer logo. Returns `true` while the splash is active
    /// (the normal state update is skipped). Any key / click / gamepad button skips it.
    pub(crate) fn update_and_render_dev_logo(&mut self, dt: f32, input: &InputState) -> bool {
        let Some(logo) = self.dev_logo.as_ref() else {
            return false;
        };
        if self.dev_logo_timer == 0.0 {
            // First splash frame: start the preloaded music exactly as the intro appears.
            self.soundtrack.start_intro(&mut self.audio);
        }
        // Clamp dt so startup hitches can't eat the intro.
        self.dev_logo_timer += dt.clamp(f32::EPSILON, 0.05);
        let skip = self.dev_logo_timer > 0.3
            && (input.mouse_left
                || input.key_escape
                || input.key_enter
                || input.key_space
                || input.gp_south_just_pressed
                || input.gp_start_just_pressed);
        if skip {
            let fade = crate::ui::dev_logo::DevLogo::fade_at(self.dev_logo_timer);
            self.renderer.draw_dev_logo(logo, fade);
            self.dev_logo = None;
            self.menu_fade_timer = crate::ui::dev_logo::MENU_FADE_IN;
            // Progress bar / now-playing toast only appears after the intro.
            self.soundtrack.show_current_toast();
            return true;
        }
        if self.dev_logo_timer >= crate::ui::dev_logo::DEV_LOGO_DURATION {
            self.dev_logo = None;
            self.menu_fade_timer = crate::ui::dev_logo::MENU_FADE_IN;
            self.soundtrack.show_current_toast();
            return false;
        }
        let fade = crate::ui::dev_logo::DevLogo::fade_at(self.dev_logo_timer);
        self.renderer.draw_dev_logo(logo, fade);
        true
    }

    pub(crate) fn update_and_render_main_menu(
        &mut self,
        input: &InputState,
        mouse_moved: bool,
        out: &mut AppOutput,
    ) {
        let mouse_pos = input.mouse_pos;
        let left_down = input.mouse_left;
        let q_down = input.key_q;
        let enter_down = input.key_enter;
        let n_down = input.key_n;
        let up_arrow_down = input.key_up;
        let down_arrow_down = input.key_down;

        let (mouse_nick_hovered, mouse_hovered_btn) = if self.is_gamepad_active && !mouse_moved {
            (false, None)
        } else if let Some((mx, my)) = mouse_pos {
            let px = mx as i32;
            let py = my as i32;
            let nick = point_in_rect(px, py, self.main_menu_nick_rect);
            let btn = find_hovered_rect(mouse_pos, &self.main_menu_rects);
            (nick, btn)
        } else {
            (false, None)
        };

        self.main_menu_nick_hovered = mouse_nick_hovered;
        let mut hovered_idx = self.menu_hovered_btn;
        if let Some(btn) = mouse_hovered_btn {
            hovered_idx = Some(btn);
            self.menu_hovered_btn = Some(btn);
        } else if !self.is_gamepad_active && mouse_pos.is_some() {
            hovered_idx = None;
        }

        if input.gp_dpad_up_just_pressed || input.gp_menu_up || (up_arrow_down && !self.prev_up_arrow_down) {
            let next = match self.menu_hovered_btn {
                Some(0) | None => 3,
                Some(i) => i - 1,
            };
            self.menu_hovered_btn = Some(next);
            hovered_idx = Some(next);
        }
        if input.gp_dpad_down_just_pressed || input.gp_menu_down || (down_arrow_down && !self.prev_down_arrow_down) {
            let next = match self.menu_hovered_btn {
                Some(3) | None => 0,
                Some(i) => i + 1,
            };
            self.menu_hovered_btn = Some(next);
            hovered_idx = Some(next);
        }

        let click_button = if left_down && !self.prev_left_down {
            mouse_hovered_btn
        } else if input.gp_south_just_pressed {
            hovered_idx
        } else {
            None
        };

        let click_nick = (left_down && !self.prev_left_down && self.main_menu_nick_hovered)
            || (n_down && !self.prev_n_down)
            || input.gp_north_just_pressed;
        if click_nick {
            self.open_edit_nickname(PreviousMenu::MainMenu);
        }

        if (enter_down && !self.prev_enter_down && (hovered_idx == Some(0) || hovered_idx.is_none())) || click_button == Some(0) {
            self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            self.state = GameState::SaveSelect;
            self.save_select_slot = self.save_slot;
            self.save_select_scroll = ((self.save_slot as usize - 1).saturating_sub(1))
                .min(MAX_SAVE_SLOTS as usize - VISIBLE_SAVE_ROWS);
            crate::log_info!("MENU", "Opened Save Selection menu from Main Menu");
        } else if click_button == Some(1) || (enter_down && !self.prev_enter_down && hovered_idx == Some(1)) {
            self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            self.state = GameState::MultiplayerMenu;
            self.multiplayer_status = None;
            self.multiplayer_is_connecting = false;
            self.multiplayer_focus = 2;
            self.selected_lan_server = crate::features::net::DEFAULT_SERVERS
                .iter()
                .position(|s| s.addr() == self.multiplayer_server_addr);
            self.lan_discovery.refresh();
            crate::log_info!("MENU", "Opened Multiplayer menu from Main Menu");
        } else if click_button == Some(2) || (enter_down && !self.prev_enter_down && hovered_idx == Some(2)) {
            self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            self.state = GameState::Settings(PreviousMenu::MainMenu);
            self.settings_hovered_opt = Some(0);
            crate::log_info!("MENU", "Opened Settings menu from Main Menu");
        } else if (q_down && !self.prev_q_down) || click_button == Some(3) || input.gp_east_just_pressed || (enter_down && !self.prev_enter_down && hovered_idx == Some(3)) {
            self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            out.quit_requested = true;
            crate::log_info!("STATE", "Quit requested from Main Menu");
        }

        // Easter egg: clicking splash text cycles to next text
        if left_down && !self.prev_left_down {
            if let Some((mx, my)) = mouse_pos {
                let cx = self.width as i32 / 2;
                let title_w = crate::graphics::font::measure_text("RUSTCRAFT", 4, 3);
                let splash_cx = cx + title_w / 2 + 10;
                let splash_cy = 138;
                let px = mx as i32;
                let py = my as i32;
                if px >= splash_cx - 70 && px <= splash_cx + 110 && py >= splash_cy - 25 && py <= splash_cy + 25 {
                    self.splash_index = (self.splash_index + 1) % crate::ui::splashes::SPLASH_TEXTS.len();
                    self.audio.play_sound(crate::audio::SoundId::UiClick, 0.6, 1.2);
                }
            }
        }

        if let Some(card) = crate::ui::main_menu_skin_preview_rect(self.width, self.height) {
            self.update_skin_preview_drag(card, input);
        }
        let skins_btn_rect = crate::ui::main_menu_skins_button_rect(self.width, self.height);
        let skins_btn_hovered = skins_btn_rect.is_some_and(|r| r.contains_mouse(mouse_pos));
        if left_down && !self.prev_left_down && skins_btn_hovered {
            self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            self.settings_tab = 4;
            self.settings_hovered_opt = Some(0);
            self.refresh_skin_browser_list();
            self.state = GameState::Settings(PreviousMenu::MainMenu);
        }

        let splash_text = crate::ui::splashes::splash_text(self.splash_index);
        let preview = crate::ui::SkinPreview3DParams::simple(
            self.local_skin.as_ref(),
            self.settings.skin_slim,
            self.skin_preview_yaw,
            self.skin_preview_pitch,
            self.total_time as f32,
        );
        self.renderer.draw_main_menu(
            hovered_idx,
            &self.settings.nickname,
            self.main_menu_nick_hovered,
            skins_btn_hovered,
            self.is_gamepad_active,
            splash_text,
            self.total_time,
            Some(preview),
        );
    }

    pub(crate) fn update_and_render_nickname_dialog(
        &mut self,
        input: &InputState,
        prev: PreviousMenu,
        _out: &mut AppOutput,
    ) {
        let mouse_pos = input.mouse_pos;
        let left_down = input.mouse_left;
        let escape_down = input.key_escape;
        let enter_down = input.key_enter;
        let tab_down = input.key_tab;
        let left_arrow_down = input.key_left;
        let right_arrow_down = input.key_right;
        let up_arrow_down = input.key_up;
        let down_arrow_down = input.key_down;

        let rects = self.nickname_dialog_rects;
        let mut hovered_idx = self.nickname_dialog_hovered_btn;

        if let Some(hovered) = find_hovered_rect(mouse_pos, &rects) {
            hovered_idx = Some(hovered);
            self.nickname_dialog_hovered_btn = Some(hovered);
        }

        // D-Pad / arrows / Tab navigation between elements:
        // 0 = Nickname input, 1 = OP Password input, 2 = Save, 3 = Random, 4 = Cancel
        let left_just = (left_arrow_down && !self.prev_left_arrow_down) || input.gp_dpad_left_just_pressed || input.gp_menu_left;
        let right_just = (right_arrow_down && !self.prev_right_arrow_down) || input.gp_dpad_right_just_pressed || input.gp_menu_right;
        let up_just = (up_arrow_down && !self.prev_up_arrow_down) || input.gp_dpad_up_just_pressed || input.gp_menu_up;
        let down_just = (down_arrow_down && !self.prev_down_arrow_down) || input.gp_dpad_down_just_pressed || input.gp_menu_down;
        let tab_just = tab_down && !self.prev_tab_down;

        if tab_just {
            self.nickname_dialog_focus = if self.nickname_dialog_focus == 0 { 1 } else { 0 };
            self.nickname_selected = false;
            self.op_password_selected = false;
            hovered_idx = Some(self.nickname_dialog_focus);
            self.nickname_dialog_hovered_btn = Some(self.nickname_dialog_focus);
        } else if left_just {
            let cur = hovered_idx.unwrap_or(2);
            let next = if cur <= 2 { 4 } else { cur - 1 };
            hovered_idx = Some(next);
            self.nickname_dialog_hovered_btn = Some(next);
        } else if right_just {
            let cur = hovered_idx.unwrap_or(1);
            let next = if cur < 2 || cur >= 4 { 2 } else { cur + 1 };
            hovered_idx = Some(next);
            self.nickname_dialog_hovered_btn = Some(next);
        } else if up_just {
            let next = match hovered_idx.unwrap_or(0) {
                0 => 0,
                1 => 0,
                _ => 1,
            };
            hovered_idx = Some(next);
            self.nickname_dialog_hovered_btn = Some(next);
            if next <= 1 {
                self.nickname_dialog_focus = next;
                self.nickname_selected = false;
                self.op_password_selected = false;
            }
        } else if down_just {
            let next = match hovered_idx.unwrap_or(0) {
                0 => 1,
                1 => 2,
                other => other,
            };
            hovered_idx = Some(next);
            self.nickname_dialog_hovered_btn = Some(next);
            if next <= 1 {
                self.nickname_dialog_focus = next;
                self.nickname_selected = false;
                self.op_password_selected = false;
            }
        }

        let text_edit = crate::app::text_input::TextEditInput::from_app(self, input);
        if self.nickname_dialog_focus == 0 {
            crate::app::text_input::apply_standard_text_edit(
                &mut self.nickname_input,
                &mut self.nickname_selected,
                24,
                |ch| ch.is_alphanumeric() || ch == '_' || ch == '-',
                &text_edit,
            );
        } else {
            crate::app::text_input::apply_standard_text_edit(
                &mut self.op_password_input,
                &mut self.op_password_selected,
                64,
                |ch| ch.is_ascii_graphic() || ch == ' ',
                &text_edit,
            );
        }

        // Randomize shortcut: Gamepad West (X)
        let r_just = input.gp_west_just_pressed;
        if r_just {
            self.nickname_input = crate::core::settings::generate_default_nickname();
            self.nickname_selected = false;
            self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
        }

        let click = (left_down && !self.prev_left_down) || input.gp_south_just_pressed;
        let enter_just = enter_down && !self.prev_enter_down;
        let esc_just = (escape_down && !self.prev_escape_down) || input.gp_east_just_pressed;

        if esc_just {
            self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            self.state = match prev {
                PreviousMenu::MainMenu => GameState::MainMenu,
                PreviousMenu::Paused => GameState::Paused,
                PreviousMenu::Settings => GameState::Settings(PreviousMenu::MainMenu),
                PreviousMenu::MultiplayerMenu => GameState::MultiplayerMenu,
            };
        } else if enter_just {
            let trimmed = self.nickname_input.trim();
            if !trimmed.is_empty() {
                self.settings.nickname = trimmed.to_string();
            } else {
                self.settings.nickname = crate::core::settings::generate_default_nickname();
            }
            self.settings.op_password = self.op_password_input.clone();
            let _ = self.settings.save();
            self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            crate::log_info!("SETTINGS", "Nickname saved as {}", self.settings.nickname);
            self.state = match prev {
                PreviousMenu::MainMenu => GameState::MainMenu,
                PreviousMenu::Paused => GameState::Paused,
                PreviousMenu::Settings => GameState::Settings(PreviousMenu::MainMenu),
                PreviousMenu::MultiplayerMenu => GameState::MultiplayerMenu,
            };
        } else if click {
            if let Some(idx) = hovered_idx {
                match idx {
                    0 => {
                        self.nickname_dialog_focus = 0;
                        self.nickname_selected = false;
                        self.op_password_selected = false;
                        let cur = self.nickname_input.clone();
                        self.request_ime("Change Nickname", &cur);
                    }
                    1 => {
                        self.nickname_dialog_focus = 1;
                        self.nickname_selected = false;
                        self.op_password_selected = false;
                        let cur = self.op_password_input.clone();
                        self.request_ime("Player Password", &cur);
                    }
                    2 => {
                        let trimmed = self.nickname_input.trim();
                        if !trimmed.is_empty() {
                            self.settings.nickname = trimmed.to_string();
                        } else {
                            self.settings.nickname = crate::core::settings::generate_default_nickname();
                        }
                        self.settings.op_password = self.op_password_input.clone();
                        let _ = self.settings.save();
                        self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                        crate::log_info!("SETTINGS", "Nickname saved as {}", self.settings.nickname);
                        self.state = match prev {
                            PreviousMenu::MainMenu => GameState::MainMenu,
                            PreviousMenu::Paused => GameState::Paused,
                            PreviousMenu::Settings => GameState::Settings(PreviousMenu::MainMenu),
                            PreviousMenu::MultiplayerMenu => GameState::MultiplayerMenu,
                        };
                    }
                    3 => {
                        self.nickname_input = crate::core::settings::generate_default_nickname();
                        self.nickname_selected = false;
                        self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                    }
                    4 => {
                        self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                        self.state = match prev {
                            PreviousMenu::MainMenu => GameState::MainMenu,
                            PreviousMenu::Paused => GameState::Paused,
                            PreviousMenu::Settings => GameState::Settings(PreviousMenu::MainMenu),
                            PreviousMenu::MultiplayerMenu => GameState::MultiplayerMenu,
                        };
                    }
                    _ => {}
                }
            }
        }

        // Render background screen based on previous menu
        match prev {
            PreviousMenu::MainMenu => {
                let splash_text = crate::ui::splashes::splash_text(self.splash_index);
                let preview = crate::ui::SkinPreview3DParams::simple(
                    self.local_skin.as_ref(),
                    self.settings.skin_slim,
                    self.skin_preview_yaw,
                    self.skin_preview_pitch,
                    self.total_time as f32,
                );
                self.renderer.draw_main_menu(
                    None,
                    &self.settings.nickname,
                    false,
                    false,
                    self.is_gamepad_active,
                    splash_text,
                    self.total_time,
                    Some(preview),
                );
            }
            PreviousMenu::Paused => {
                self.renderer.draw_pause_menu(
                    self.fly_mode,
                    None,
                    self.is_gamepad_active,
                    !self.is_multiplayer || self.is_hosting_multiplayer,
                    self.is_hosting_multiplayer,
                    self.multiplayer_status.as_deref(),
                );
            }
            PreviousMenu::Settings => {
                let server_ip = self.profiler_server.as_ref().map(|s| s.ip_address.as_str()).unwrap_or("127.0.0.1");
                let skin_view = crate::ui::SkinBrowserView {
                    files: &self.skin_browser_files,
                    page: self.skin_browser_page,
                    active_skin: self.local_skin.as_ref(),
                    status_msg: self.skin_browser_status.as_deref(),
                    preview_yaw: self.skin_preview_yaw,
                    preview_pitch: self.skin_preview_pitch,
                    idle_time: self.total_time as f32,
                };
                self.renderer.draw_settings_menu(
                    &self.settings,
                    self.settings_tab,
                    None,
                    None,
                    server_ip,
                    false,
                    mouse_pos,
                    self.is_gamepad_active,
                    skin_view,
                );
            }
            PreviousMenu::MultiplayerMenu => {
                self.renderer.draw_multiplayer_menu(&self.settings.nickname, &self.settings.op_password, &self.multiplayer_server_addr, self.multiplayer_focus, None, None, false, &self.lan_discovery.servers, self.selected_lan_server, false);
            }
        }

        let cursor_visible = (self.total_time * 2.5).fract() < 0.5;
        let active_selected = if self.nickname_dialog_focus == 0 {
            self.nickname_selected
        } else {
            self.op_password_selected
        };
        self.renderer.draw_nickname_dialog(
            &self.nickname_input,
            &self.op_password_input,
            self.nickname_dialog_focus,
            active_selected,
            hovered_idx,
            cursor_visible,
            self.is_gamepad_active,
        );
    }

    pub fn open_edit_nickname(&mut self, prev: PreviousMenu) {
        let current_nick = self.settings.nickname.clone();
        self.nickname_input = current_nick.clone();
        self.nickname_selected = false;
        self.op_password_input = self.settings.op_password.clone();
        self.op_password_selected = false;
        self.nickname_dialog_focus = 0;
        self.nickname_dialog_hovered_btn = Some(0);
        self.state = GameState::EditNickname(prev);
        self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
        crate::log_info!("MENU", "Opened Change Nickname dialogue");
        self.request_ime("Change Nickname", &current_nick);
    }

    /// Requests opening the platform on-screen keyboard (IME) on systems like PS Vita / Android.
    pub fn request_ime(&mut self, title: &str, initial_text: &str) {
        self.ime_requested = Some((title.to_string(), initial_text.to_string()));
        self.is_ime_active = true;
    }

    /// Applies text entered from an IME on-screen keyboard (e.g. from Vita or Android).
    pub fn apply_ime_text(&mut self, text: &str) {
        self.is_ime_active = false;
        self.ime_requested = None;
        if (matches!(self.state, GameState::MultiplayerMenu) && self.multiplayer_focus == 1)
            || (matches!(self.state, GameState::EditNickname(_)) && self.nickname_dialog_focus == 1)
        {
            let filtered: String = text
                .chars()
                .filter(|c| c.is_ascii_graphic() || *c == ' ')
                .take(64)
                .collect();
            self.op_password_input = filtered.clone();
            self.settings.op_password = filtered;
            let _ = self.settings.save();
            return;
        }
        let filtered: String = text
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
            .take(24)
            .collect();
        if !filtered.is_empty() {
            self.settings.nickname = filtered;
            let _ = self.settings.save();
            crate::log_info!("SETTINGS", "Nickname updated via IME to {}", self.settings.nickname);
        }
        if let GameState::EditNickname(prev) = self.state {
            self.state = match prev {
                PreviousMenu::MainMenu => GameState::MainMenu,
                PreviousMenu::Paused => GameState::Paused,
                PreviousMenu::Settings => GameState::Settings(PreviousMenu::MainMenu),
                PreviousMenu::MultiplayerMenu => GameState::MultiplayerMenu,
            };
        }
    }

    /// Cancels active IME dialog without changing state.
    pub fn cancel_ime(&mut self) {
        self.is_ime_active = false;
        self.ime_requested = None;
    }

    /// Returns true when any text input field or chat prompt is actively receiving keystrokes,
    /// triggering the soft keyboard IME on platforms like Android and PS Vita.
    pub fn is_text_input_active(&self) -> bool {
        self.chat.is_open
            || matches!(self.state, GameState::EditNickname(_))
            || (matches!(self.state, GameState::MultiplayerMenu) && self.multiplayer_focus <= 2)
            || (matches!(self.state, GameState::CreateWorld) && (self.create_world_focus == 0 || self.create_world_focus == 1))
            || (matches!(self.state, GameState::WorldMap) && self.worldmap.creating_waypoint)
            || (matches!(self.state, GameState::Inventory) && self.creative_search_focused)
            || matches!(self.state, GameState::ControlsRebind(_))
            || self.is_ime_active
    }
}
