//! Synchronizacja stanu gry z serwerem (pakiety gracza, chunki, portale, pogoda oraz encje autorytatywne).

use crate::core::math::Vec3;

use super::super::{AppOutput, RustCraftApp};

impl RustCraftApp {
    pub(crate) fn apply_weather_snapshot(&mut self, weather: crate::net::protocol::WeatherSnapshot) {
        self.world.weather.set_network_state(
            match weather.current_type {
                0 => crate::world::WeatherType::Clear,
                1 => crate::world::WeatherType::Rain,
                _ => crate::world::WeatherType::Thunder,
            },
            weather.timer,
            weather.rain_strength,
            weather.thunder_strength,
            weather.lightning_timer,
            weather.lightning_flash,
            weather.rng_state,
            weather
                .active_lightning
                .into_iter()
                .map(|bolt| {
                    let mut strike = crate::world::LightningStrike::new(
                        Vec3::new(bolt.x, bolt.y, bolt.z),
                        bolt.max_duration,
                        bolt.seed,
                    );
                    strike.timer = bolt.timer;
                    strike
                })
                .collect(),
        );
    }

    /// Returns `true` when connected to a multiplayer server (including a hosted session)
    /// and currently displaying an in-game menu overlay where the world must keep running.
    pub(crate) fn is_live_multiplayer_menu_state(&self) -> bool {
        self.net_client.as_ref().is_some_and(|c| c.is_connected)
            && matches!(
                self.state,
                crate::app::GameState::Paused
                    | crate::app::GameState::Settings(crate::app::PreviousMenu::Paused)
                    | crate::app::GameState::ControlsRebind(crate::app::PreviousMenu::Paused)
                    | crate::app::GameState::AchievementTree
                    | crate::app::GameState::Questbook
                    | crate::app::GameState::Inventory
                    | crate::app::GameState::Chest { .. }
                    | crate::app::GameState::Furnace { .. }
                    | crate::app::GameState::VillagerTrade { .. }
                    | crate::app::GameState::WorldMap
                    | crate::app::GameState::DeathScreen
                    | crate::app::GameState::ScriptModal
            )
    }

    /// Keeps networking, chunk streaming, weather, and entity interpolation alive while
    /// an in-game menu (such as Pause) is open in multiplayer or a hosted session.
    pub(crate) fn tick_multiplayer_in_menu(&mut self, dt: f32, out: &mut AppOutput) {
        self.chat.update(dt);
        self.poll_playing_network_incoming(dt, out);

        let simulate_paused_player = !self.server_pause_should_stop_player
            && !self.player.is_dead()
            && matches!(
                self.state,
                crate::app::GameState::Paused
                    | crate::app::GameState::Settings(crate::app::PreviousMenu::Paused)
                    | crate::app::GameState::ControlsRebind(crate::app::PreviousMenu::Paused)
                    | crate::app::GameState::AchievementTree
                    | crate::app::GameState::Questbook
                    | crate::app::GameState::Inventory
                    | crate::app::GameState::Chest { .. }
                    | crate::app::GameState::Furnace { .. }
                    | crate::app::GameState::VillagerTrade { .. }
                    | crate::app::GameState::ScriptModal
                    | crate::app::GameState::WorldMap
            );
        if simulate_paused_player {
            self.tick_paused_multiplayer_physics(dt, out);
        }

        if let Some(client) = &mut self.net_client {
            if client.is_connected && !self.player.is_dead() {
                let max_vd = crate::core::settings::max_render_distance().min(128).max(2);
                let desired_vd = self.settings.render_distance.clamp(2, max_vd) as u8;
                if client.last_sent_view_distance != desired_vd {
                    client.send_view_distance(desired_vd);
                }
                let now = crate::platform::system::monotonic_seconds();
                let sync_interval = if simulate_paused_player { 0.05 } else { 0.25 };
                if (now - client.last_move_sent) >= sync_interval {
                    let active_dim = self.world.active_dimension.to_u8();
                    client.send_position(
                        self.camera.position,
                        self.camera.yaw,
                        self.camera.pitch,
                        if simulate_paused_player {
                            false
                        } else {
                            self.crouch_toggled
                        },
                        false,
                        false,
                        active_dim,
                    );
                    client.last_move_sent = now;
                }
            }
        }

        if self.net_client.as_ref().is_some_and(|c| c.is_connected) {
            let is_creative = self.player.gamemode == crate::gameplay::player::GameMode::Creative;
            self.world.tick_client_time(dt);
            self.world.weather.tick_client_visuals(dt);
            self.world.update_with_simulation_centers(
                self.camera.position,
                self.settings.render_distance,
                &[],
            );
            self.world.update_portal_streaming(self.camera.position);
            self.world.update_chest_animations(dt, None);
            self.mob_manager.tick_network_interpolation(dt);
            self.portal_mob_manager.tick_network_interpolation(dt);
            self.tick_items_arrows_and_bobber(dt, is_creative, false);
            self.world.pending_explosions.clear();
            self.particles.update(dt);
        }
    }

    pub(super) fn poll_playing_network_incoming(&mut self, dt: f32, out: &mut AppOutput) {
        let active_dim = self.world.active_dimension.to_u8();
        if self.net_client.is_some() {
            let mut events = std::mem::take(&mut self.pending_network_events);
            let mut local_id = None;
            let mut remote_hurt_positions = Vec::new();
            if let Some(client) = &mut self.net_client {
                events.extend(client.update(dt));
                local_id = client.local_id;
                for ev in &events {
                    if let crate::net::NetworkEvent::PlayerHurt { victim_id, .. } = ev {
                        if local_id != Some(*victim_id) {
                            if let Some(rp) = client.remote_players.get(victim_id) {
                                if !rp.is_dead && rp.dimension == active_dim {
                                    remote_hurt_positions.push(rp.pos);
                                }
                            }
                        }
                    }
                }
            }
            for pos in remote_hurt_positions {
                self.particles.spawn_mob_hit(pos);
            }
            let mut pending = std::mem::take(&mut self.pending_network_events);
            pending.extend(events);
            self.process_network_events(pending, local_id, out);
        } else if let Some(session) = &mut self.local_session {
            let local_events = session.drain_pending();
            if !local_events.is_empty() {
                self.apply_local_session_events(local_events, out);
            }
        }
    }

    pub(super) fn sync_playing_player_pre_actions(&mut self) {
        let max_vd = crate::core::settings::max_render_distance().min(128).max(2);
        let desired_vd = self.settings.render_distance.clamp(2, max_vd) as u8;
        let active_dim = self.world.active_dimension.to_u8();

        if let Some(client) = &mut self.net_client {
            if client.is_connected && client.last_sent_view_distance != desired_vd {
                client.send_view_distance(desired_vd);
            }
            let now = crate::platform::system::monotonic_seconds();
            if (now - client.last_move_sent) >= 0.05 {
                client.send_position(
                    self.camera.position,
                    self.camera.yaw,
                    self.camera.pitch,
                    self.crouch_toggled,
                    self.sprint_toggled,
                    self.player.is_blocking,
                    active_dim,
                );
                client.last_move_sent = now;
            }
            if client.is_connected
                && client.last_sent_hotbar_slot != self.player.selected_hotbar_slot
            {
                client.send_select_hotbar_slot(self.player.selected_hotbar_slot);
            }
        } else if let Some(session) = &mut self.local_session {
            if session.last_view_distance != desired_vd {
                session.send_view_distance(desired_vd);
            }
            session.send_position(
                self.camera.position,
                self.camera.yaw,
                self.camera.pitch,
                self.crouch_toggled,
                self.sprint_toggled,
                self.player.is_blocking,
                active_dim,
            );
            if session
                .core
                .players
                .get(&session.local_player_id)
                .is_some_and(|p| p.selected_hotbar_slot != self.player.selected_hotbar_slot)
            {
                session.send_select_hotbar_slot(self.player.selected_hotbar_slot);
            }
        }
    }

    pub(super) fn flush_playing_actions_and_tick_session(&mut self, dt: f32, out: &mut AppOutput) {
        let network_block_changes: Vec<_> = self.world.take_network_changes().collect();
        if let Some(client) = &mut self.net_client {
            if client.is_connected
                && network_block_changes.iter().any(|&(_, _, b)| {
                    let blk = crate::features::blocks::BlockId::from_u8(b);
                    blk.is_stairs() || blk == crate::features::blocks::BlockId::Bed
                })
            {
                client.send_position(
                    self.camera.position,
                    self.camera.yaw,
                    self.camera.pitch,
                    self.crouch_toggled,
                    self.sprint_toggled,
                    self.player.is_blocking,
                    self.world.active_dimension.to_u8(),
                );
            }
            for (dim, pos, block) in network_block_changes {
                client.send_block_change(pos.x, pos.y, pos.z, block, dim.to_u8());
            }
        } else if let Some(session) = &mut self.local_session {
            for (dim, pos, block) in network_block_changes {
                session.send_block_change(pos.x, pos.y, pos.z, block, dim.to_u8());
            }
            let local_events = session.tick(dt);
            self.apply_local_session_events(local_events, out);
        }
    }

    pub(crate) fn process_network_events(
        &mut self,
        events: Vec<crate::net::NetworkEvent>,
        local_id: Option<u32>,
        out: &mut AppOutput,
    ) {
        let mut should_disconnect = None;
        let mut pending_mods = Vec::new();
        let mut received_player_data = None;
        let mut received_inventory_sync = None;
        for ev in events {
            use crate::features::net::protocol::ServerPacket;
            use crate::net::NetworkEvent;
            let pkt = match ev {
                NetworkEvent::BlockChanged { x, y, z, block, meta, dimension } => {
                    Some(ServerPacket::BlockChange { x, y, z, block, meta, dimension })
                }
                NetworkEvent::ChunkData { dimension, cx, cz, compressed } => {
                    if self.world.is_remote_world {
                        let dim = crate::world::DimensionId::from_u8(dimension);
                        match self.world.queue_network_chunk(dim, cx, cz, compressed) {
                            Ok(true) => self.worldmap.invalidate_chunk(dimension, cx, cz),
                            Ok(false) => {}
                            Err(err) => {
                                crate::log_warn!(
                                    "NETWORK",
                                    "Failed to apply streamed chunk ({}, {}): {}",
                                    cx,
                                    cz,
                                    err
                                );
                            }
                        }
                    }
                    None
                }
                NetworkEvent::ChunkUnload { dimension, cx, cz } => {
                    Some(ServerPacket::ChunkUnload { dimension, cx, cz })
                }
                NetworkEvent::PortalSync { portals } => Some(ServerPacket::PortalSync { portals }),
                NetworkEvent::PortalAdded { portal } => Some(ServerPacket::PortalAdded { portal }),
                NetworkEvent::PortalRemoved { portal_id } => {
                    Some(ServerPacket::PortalRemoved { portal_id })
                }
                NetworkEvent::PlayerState { dimension, pos: Some(pos), just_died: true, .. } => {
                    if dimension == self.world.active_dimension.to_u8() {
                        self.particles.spawn_mob_death_poof(pos);
                    }
                    None
                }
                NetworkEvent::ChatMessage { sender, text, is_system } => {
                    Some(ServerPacket::ChatMessage { sender, text, is_system })
                }
                NetworkEvent::TimeSync { time_of_day } => {
                    Some(ServerPacket::TimeSync { time_of_day })
                }
                NetworkEvent::Teleport { x, y, z, dimension, teleport_id } => {
                    Some(ServerPacket::Teleport { x, y, z, dimension, teleport_id })
                }
                NetworkEvent::PlayerVitalsSync {
                    health, max_health, hunger, max_hunger, saturation, exhaustion, air,
                    max_air, death_cause, fire_timer,
                } => Some(ServerPacket::PlayerVitalsSync {
                    health, max_health, hunger, max_hunger, saturation, exhaustion, air,
                    max_air, death_cause, fire_timer,
                }),
                NetworkEvent::PlayerHurt {
                    victim_id, attacker_id, damage, knockback_x, knockback_z,
                } => Some(ServerPacket::PlayerHurt {
                    victim_id, attacker_id, damage, knockback_x, knockback_z,
                }),
                NetworkEvent::MobSnapshot { mobs } => Some(ServerPacket::MobSnapshot { mobs }),
                NetworkEvent::ArrowSync { arrows } => Some(ServerPacket::ArrowSync { arrows }),
                NetworkEvent::ArrowHitPlayer { arrow_id, damage, knockback_x, knockback_z } => {
                    Some(ServerPacket::ArrowHitPlayer { arrow_id, damage, knockback_x, knockback_z })
                }
                NetworkEvent::ItemSync { items } => Some(ServerPacket::ItemSync { items }),
                NetworkEvent::TntSync { tnts } => Some(ServerPacket::TntSync { tnts }),
                NetworkEvent::ContainerSync {
                    rev, dimension, kind, x, y, z, chest, furnace,
                } => Some(ServerPacket::ContainerSync {
                    rev, dimension, kind, x, y, z, chest, furnace,
                }),
                NetworkEvent::WorldEvent { event_kind, dimension, x, y, z, param } => {
                    Some(ServerPacket::WorldEvent { event_kind, dimension, x, y, z, param })
                }
                NetworkEvent::PlayerDataLoaded { data } => {
                    received_player_data = Some(data);
                    None
                }
                NetworkEvent::ModsSynchronized { mods } => {
                    pending_mods.extend(mods);
                    None
                }
                NetworkEvent::Disconnected { reason } => {
                    should_disconnect = Some(reason);
                    None
                }
                NetworkEvent::PermissionsChanged { gamemode, permission_level, allow_fly } => {
                    Some(ServerPacket::PlayerPermissions { gamemode, permission_level, allow_fly })
                }
                NetworkEvent::InventorySync { rev, inv } => {
                    received_inventory_sync = Some((rev, inv));
                    None
                }
                NetworkEvent::QuestProgressSync { data } => {
                    Some(ServerPacket::QuestProgressSync { data })
                }
                NetworkEvent::ServerFeatures {
                    enable_rether,
                    enable_quests,
                    enable_minimap,
                    enable_worldmap,
                    worldmap_full_visibility,
                    worldmap_max_zoom_out,
                    pause_should_stop_player,
                    enable_villager_trading,
                    spawn_protection,
                    world_spawn_x,
                    world_spawn_z,
                } => Some(ServerPacket::ServerFeatures {
                    enable_rether,
                    enable_quests,
                    enable_minimap,
                    enable_worldmap,
                    worldmap_full_visibility,
                    worldmap_max_zoom_out,
                    pause_should_stop_player,
                    enable_villager_trading,
                    spawn_protection,
                    world_spawn_x,
                    world_spawn_z,
                }),
                NetworkEvent::WorldMapTileData {
                    dimension,
                    zoom,
                    tx,
                    tz,
                    compressed_rgb,
                } => Some(ServerPacket::WorldMapTileData {
                    dimension,
                    zoom,
                    tx,
                    tz,
                    compressed_rgb,
                }),
                NetworkEvent::WorldBorderSync {
                    size,
                    center_x,
                    center_z,
                } => Some(ServerPacket::WorldBorderSync {
                    size,
                    center_x,
                    center_z,
                }),
                NetworkEvent::NametagConfigSync {
                    nametag_distance,
                    show_player_health,
                } => Some(ServerPacket::NametagConfigSync {
                    nametag_distance,
                    show_player_health,
                }),
                NetworkEvent::PlayerHealthSync { .. } => None,
                NetworkEvent::PlayerEatingSync { .. } => None,
                NetworkEvent::AchievementProgressSync { data } => {
                    Some(ServerPacket::AchievementProgressSync { data })
                }
                NetworkEvent::CommandEffect { effect, amplifier, duration } => {
                    Some(ServerPacket::PlayerCommandEffect { effect, amplifier, duration })
                }
                NetworkEvent::WeatherSync { weather } => {
                    Some(ServerPacket::WeatherSync { weather })
                }
                NetworkEvent::PlayerLeft { id } => {
                    self.remote_break_progress.remove(&id);
                    self.remote_player_skins.remove(&id);
                    None
                }
                NetworkEvent::BlockBreakProgress {
                    breaker_id,
                    dimension,
                    x,
                    y,
                    z,
                    stage,
                } => Some(ServerPacket::BlockBreakProgress {
                    breaker_id,
                    dimension,
                    x,
                    y,
                    z,
                    stage,
                }),
                NetworkEvent::PlayerSkinSync {
                    player_id,
                    skin_data,
                } => Some(ServerPacket::PlayerSkinSync {
                    player_id,
                    skin_data: crate::features::net::protocol::SkinPayload(skin_data),
                }),
                NetworkEvent::HudOverlay { op } => Some(ServerPacket::HudOverlay { op }),
                NetworkEvent::ScriptModalOpen {
                    modal_id,
                    title,
                    kind,
                } => Some(ServerPacket::ScriptModalOpen {
                    modal_id,
                    title,
                    kind,
                }),
                NetworkEvent::ScriptModalClose { modal_id } => {
                    Some(ServerPacket::ScriptModalClose { modal_id })
                }
                NetworkEvent::ItemMetaSync { entries } => {
                    Some(ServerPacket::ItemMetaSync { entries })
                }
                NetworkEvent::TeamSync { teams, assignments } => {
                    Some(ServerPacket::TeamSync { teams, assignments })
                }
                NetworkEvent::CustomSound {
                    sound_name,
                    x,
                    y,
                    z,
                    is_3d,
                    volume,
                    pitch,
                } => Some(ServerPacket::CustomSound {
                    sound_name,
                    x,
                    y,
                    z,
                    is_3d,
                    volume,
                    pitch,
                }),
                NetworkEvent::ParticleBurst {
                    kind,
                    dimension,
                    x,
                    y,
                    z,
                    count,
                    spread,
                    r,
                    g,
                    b,
                } => Some(ServerPacket::ParticleBurst {
                    kind,
                    dimension,
                    x,
                    y,
                    z,
                    count,
                    spread,
                    r,
                    g,
                    b,
                }),
                NetworkEvent::PlayerVelocity { vx, vy, vz } => {
                    Some(ServerPacket::PlayerVelocity { vx, vy, vz })
                }
                NetworkEvent::WorldReset {
                    world_id,
                    env_dimension,
                    spawn_x,
                    spawn_y,
                    spawn_z,
                    time_of_day,
                } => Some(ServerPacket::WorldReset {
                    world_id,
                    env_dimension,
                    spawn_x,
                    spawn_y,
                    spawn_z,
                    time_of_day,
                }),
                NetworkEvent::HologramSync { ops } => Some(ServerPacket::HologramSync { ops }),
                NetworkEvent::NpcSkinSync {
                    skin_hash,
                    skin_data,
                } => Some(ServerPacket::NpcSkinSync {
                    skin_hash,
                    skin_data: crate::features::net::protocol::SkinPayload(skin_data),
                }),
                NetworkEvent::Connected { .. } | NetworkEvent::PlayerState { .. } => None,
            };
            if let Some(pkt) = pkt {
                self.apply_server_packet(pkt, local_id, out);
            }
        }
        if !pending_mods.is_empty() {
            self.sync_server_mods(pending_mods);
        }
        if let Some(reason) = should_disconnect {
            self.handle_multiplayer_disconnect(reason);
            out.request_release_mouse = true;
        }
        if self.is_multiplayer {
            if let Some(Some(data)) = received_player_data {
                self.apply_multiplayer_player_data(data);
            }
        }
        if let Some((rev, inv)) = received_inventory_sync {
            self.apply_server_packet(
                crate::features::net::protocol::ServerPacket::InventorySync { rev, inv },
                local_id,
                out,
            );
        }
        if self.world.is_remote_world {
            let budget = (crate::platform::capabilities().max_chunks_integrated_per_frame * 3).max(4);
            for (dim, cx, cz) in self.world.poll_decoded_network_chunks(budget) {
                self.worldmap.invalidate_chunk(dim.to_u8(), cx, cz);
            }
        }
    }
}
