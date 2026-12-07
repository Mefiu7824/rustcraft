//! Menu gry wieloosobowej, odkrywanie serwerów LAN i obsługa stanu łączenia (`MultiplayerMenu`, `MultiplayerConnecting`).

use crate::core::math::Vec3;
use crate::features::net::NetworkEvent;
use crate::features::player::GameMode;
use crate::features::world::{DimensionId, World};

use crate::app::{AppOutput, GameState, InputState, RustCraftApp};

impl RustCraftApp {
    pub(crate) fn update_and_render_multiplayer_menu(
        &mut self,
        _dt: f32,
        input: &InputState,
        _out: &mut AppOutput,
    ) {
        let mouse_pos = input.mouse_pos;
        let left_down = input.mouse_left;
        let f5_down = input.key_f5;
        let tab_down = input.key_tab;
        let up_arrow_down = input.key_up;
        let down_arrow_down = input.key_down;
        let escape_down = input.key_escape;
        let q_down = input.key_q;
        let enter_down = input.key_enter;

        self.lan_discovery.update();

        if (f5_down && !self.prev_f5_down) || input.gp_north_just_pressed {
            self.lan_discovery.refresh();
            crate::log_info!("LAN", "LAN server discovery refreshed via hotkey");
        }
        if input.gp_west_just_pressed {
            self.settings.nickname = crate::core::settings::generate_default_nickname();
            self.multiplayer_text_selected = false;
            let _ = self.settings.save();
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
        }

        let rects = self.multiplayer_menu_rects;
        let mut hovered_idx = None;
        if let Some((mx, my)) = mouse_pos {
            let px = mx as i32;
            let py = my as i32;
            for (i, &(bx, by, bw, bh)) in rects.iter().enumerate() {
                if px >= bx && px < bx + bw && py >= by && py < by + bh {
                    hovered_idx = Some(i);
                    break;
                }
            }
        }

        let click = (left_down && !self.prev_left_down) || input.gp_south_just_pressed;
        if click {
            if let Some(idx) = hovered_idx {
                self.audio
                    .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                match idx {
                    0 => {
                        self.multiplayer_focus = 0;
                        self.multiplayer_text_selected = false;
                        let nick = self.settings.nickname.clone();
                        self.request_ime("Multiplayer Nickname", &nick);
                    }
                    1 => {
                        self.settings.nickname = crate::core::settings::generate_default_nickname();
                        self.multiplayer_text_selected = false;
                        let _ = self.settings.save();
                        crate::log_info!(
                            "SETTINGS",
                            "Nickname randomized to {}",
                            self.settings.nickname
                        );
                    }
                    2 => {
                        self.multiplayer_focus = 1;
                        self.multiplayer_text_selected = false;
                        let pw = self.settings.op_password.clone();
                        self.request_ime("Player Password", &pw);
                    }
                    3 => {
                        self.multiplayer_focus = 2;
                        self.multiplayer_text_selected = false;
                    }
                    4 => {
                        self.start_multiplayer_connect();
                    }
                    5 => {
                        let _ = self.settings.save();
                        self.state = GameState::MainMenu;
                        crate::log_info!("MENU", "Returned to Main Menu from Multiplayer menu");
                    }
                    6 => {
                        self.lan_discovery.refresh();
                        crate::log_info!("LAN", "LAN server discovery refreshed via button click");
                    }
                    7..=10 => {
                        let slot = idx - 7;
                        let defaults = crate::features::net::DEFAULT_SERVERS;
                        if slot < defaults.len() {
                            self.selected_lan_server = Some(slot);
                            let s = &defaults[slot];
                            self.multiplayer_server_addr = s.addr();
                            crate::log_info!(
                                "NET",
                                "Selected default server {}: {}",
                                s.name,
                                s.addr()
                            );
                        } else {
                            let visible_lan: Vec<_> = self
                                .lan_discovery
                                .servers
                                .iter()
                                .filter(|lan| !defaults.iter().any(|def| def.addr() == lan.addr()))
                                .collect();
                            let lan_idx = slot - defaults.len();
                            if let Some(s) = visible_lan.get(lan_idx) {
                                self.selected_lan_server = Some(slot);
                                self.multiplayer_server_addr = s.addr();
                                crate::log_info!(
                                    "LAN",
                                    "Selected LAN server {}: {}",
                                    s.motd,
                                    s.addr()
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        if (tab_down && !self.prev_tab_down) || (down_arrow_down && !self.prev_down_arrow_down) {
            self.multiplayer_focus = (self.multiplayer_focus + 1) % 3;
            self.multiplayer_text_selected = false;
        } else if up_arrow_down && !self.prev_up_arrow_down {
            self.multiplayer_focus = (self.multiplayer_focus + 2) % 3;
            self.multiplayer_text_selected = false;
        }
        if (escape_down && !self.prev_escape_down)
            || (q_down && !self.prev_q_down)
            || input.gp_east_just_pressed
        {
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            let _ = self.settings.save();
            self.state = GameState::MainMenu;
            crate::log_info!("MENU", "Returned to Main Menu from Multiplayer menu");
        }
        if (enter_down && !self.prev_enter_down) || input.gp_start_just_pressed {
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            self.start_multiplayer_connect();
        }

        let text_edit = crate::app::text_input::TextEditInput::from_app(self, input);
        if self.multiplayer_focus == 0 {
            crate::app::text_input::apply_standard_text_edit(
                &mut self.settings.nickname,
                &mut self.multiplayer_text_selected,
                24,
                |ch| ch.is_alphanumeric() || ch == '_' || ch == '-',
                &text_edit,
            );
        } else if self.multiplayer_focus == 1 {
            crate::app::text_input::apply_standard_text_edit(
                &mut self.settings.op_password,
                &mut self.multiplayer_text_selected,
                64,
                |ch| ch.is_ascii_graphic() || ch == ' ',
                &text_edit,
            );
        } else {
            crate::app::text_input::apply_standard_text_edit(
                &mut self.multiplayer_server_addr,
                &mut self.multiplayer_text_selected,
                256,
                |ch| ch.is_ascii() && !ch.is_whitespace(),
                &text_edit,
            );
        }

        self.renderer.draw_multiplayer_menu(
            &self.settings.nickname,
            &self.settings.op_password,
            &self.multiplayer_server_addr,
            self.multiplayer_focus,
            hovered_idx,
            self.multiplayer_status.as_deref(),
            self.multiplayer_is_connecting,
            &self.lan_discovery.servers,
            self.selected_lan_server,
            self.lan_discovery.is_refreshing,
        );
    }

    pub(crate) fn update_and_render_multiplayer_connecting(
        &mut self,
        dt: f32,
        _input: &InputState,
        out: &mut AppOutput,
    ) {
        let (server_addr, start_time_secs) = match &self.state {
            GameState::MultiplayerConnecting {
                server_addr,
                start_time_secs,
            } => (server_addr.clone(), *start_time_secs),
            _ => unreachable!(),
        };
        if (crate::platform::system::monotonic_seconds() - start_time_secs) > 10.0 {
            let was_hosting = self.is_hosting_multiplayer;
            let error = "Connection timed out (no response from server)";
            self.multiplayer_status = Some(error.to_string());
            self.multiplayer_is_connecting = false;
            self.net_client = None;
            self.pending_network_events.clear();
            self.stop_host_multiplayer();
            self.show_multiplayer_toast(error, true);
            self.state = if was_hosting {
                GameState::Paused
            } else {
                GameState::MultiplayerMenu
            };
            crate::log_warn!("NETWORK", "Connection to {} timed out", server_addr);
        } else if let Some(client) = &mut self.net_client {
            let events = client.update(dt);
            let mut connected_result = None;
            let mut disconnected_err = None;
            let mut pending_mods = Vec::new();
            let mut player_data_result = None;

            for ev in events {
                match ev {
                    NetworkEvent::ModsSynchronized { mods } => {
                        pending_mods.extend(mods);
                    }
                    NetworkEvent::Connected {
                        player_id,
                        spawn_x,
                        spawn_y,
                        spawn_z,
                        time_of_day,
                        gamemode,
                        permission_level,
                        allow_fly,
                        dimension,
                        ..
                    } => {
                        connected_result = Some((
                            player_id,
                            spawn_x,
                            spawn_y,
                            spawn_z,
                            time_of_day,
                            gamemode,
                            permission_level,
                            allow_fly,
                            dimension,
                        ));
                    }
                    NetworkEvent::Disconnected { reason } => {
                        disconnected_err = Some(reason);
                    }
                    NetworkEvent::PlayerDataLoaded { data } => {
                        player_data_result = Some(data);
                    }
                    other => self.pending_network_events.push(other),
                }
            }

            if !pending_mods.is_empty() {
                let downloaded = self.sync_server_mods(pending_mods);
                self.multiplayer_status = Some(format!(
                    "Synchronized {} mod(s) from server...",
                    downloaded
                ));
            }

            if let Some((
                player_id,
                spawn_x,
                spawn_y,
                spawn_z,
                time_of_day,
                gamemode,
                permission_level,
                allow_fly,
                dimension,
            )) = connected_result
            {
                crate::log_info!(
                    "NETWORK",
                    "Connected! Assigned Player ID: {}, Spawn: ({:.1}, {:.1}, {:.1}), Perm: {}, GM: {}, Dim: {}",
                    player_id,
                    spawn_x,
                    spawn_y,
                    spawn_z,
                    permission_level,
                    gamemode,
                    dimension
                );
                self.permission_level = permission_level;
                self.allow_fly = allow_fly;
                self.server_spawn_pos = Vec3::new(spawn_x, spawn_y, spawn_z);
                let server_mode = GameMode::from_u8(gamemode);
                if self.is_hosting_multiplayer {
                    self.world.set_authoritative_time(time_of_day);
                } else {
                    self.seed = 0;
                    self.world = World::new_client(DimensionId::from_u8(dimension));
                    self.renderer.clear_mesh_cache();
                    self.world.player_position = Vec3::new(spawn_x, spawn_y, spawn_z);
                    self.camera.position = Vec3::new(spawn_x, spawn_y, spawn_z);
                    self.world.set_authoritative_time(time_of_day);
                    self.vertical_velocity = 0.0;
                    self.horiz_velocity = Vec3::zero();
                    self.player.has_landed = false;
                    self.player.reset(server_mode);
                    if server_mode.is_spectator() {
                        self.fly_mode = true;
                        self.fly_velocity = Vec3::zero();
                    } else if !self.can_fly() {
                        self.fly_mode = false;
                        self.fly_velocity = Vec3::zero();
                    }
                }
                self.remote_player_skins.clear();
                if let Some(client) = &mut self.net_client {
                    let max_vd = crate::core::settings::max_render_distance().min(128).max(2);
                    client.send_view_distance(self.settings.render_distance.clamp(2, max_vd) as u8);
                    if let (Some(skin), Some(png_bytes)) =
                        (&self.local_skin, &self.local_skin_png)
                    {
                        client.send_player_skin(skin.variant.to_u8(), png_bytes.clone());
                    }
                }
                match player_data_result {
                    Some(Some(data)) => self.apply_multiplayer_player_data(data),
                    Some(None) | None => {}
                }
                self.death_message_sent = false;
                self.is_multiplayer = true;
                self.multiplayer_is_connecting = false;
                if self.is_hosting_multiplayer {
                    if let Some(invite) = &self.multiplayer_invite {
                        crate::platform::clipboard::set_clipboard(invite);
                    }
                    self.multiplayer_status =
                        Some(crate::core::i18n::t("multiplayer.hosting_status").to_string());
                    self.show_multiplayer_toast(
                        crate::core::i18n::t("multiplayer.host_ready_toast"),
                        false,
                    );
                } else {
                    self.multiplayer_status =
                        Some(crate::core::i18n::t("multiplayer.joined_toast").to_string());
                    self.show_multiplayer_toast(
                        crate::core::i18n::t("multiplayer.joined_toast"),
                        false,
                    );
                }
                self.chat.add_message(
                    format!(
                        "[Server] Connected to multiplayer server as {}",
                        self.settings.nickname
                    ),
                    crate::ui::pack_color(1.0, 1.0, 0.4),
                );
                if let Some(invite) = &self.multiplayer_invite {
                    self.chat.add_message(
                        format!("[Relay] Share this invite: {invite}"),
                        crate::ui::pack_color(0.35, 0.9, 1.0),
                    );
                }
                self.state = GameState::Playing;
                out.request_capture_mouse = true;
            } else if let Some(err) = disconnected_err {
                let was_hosting = self.is_hosting_multiplayer;
                crate::log_warn!("NETWORK", "Disconnected while connecting: {}", err);
                self.multiplayer_status = Some(err.clone());
                self.multiplayer_is_connecting = false;
                self.net_client = None;
                self.pending_network_events.clear();
                self.stop_host_multiplayer();
                self.show_multiplayer_toast(err, true);
                self.state = if was_hosting {
                    GameState::Paused
                } else {
                    GameState::MultiplayerMenu
                };
            }
        }

        self.renderer.draw_multiplayer_menu(
            &self.settings.nickname,
            &self.settings.op_password,
            &self.multiplayer_server_addr,
            self.multiplayer_focus,
            None,
            Some("Connecting to server..."),
            true,
            &self.lan_discovery.servers,
            self.selected_lan_server,
            false,
        );
    }
}
