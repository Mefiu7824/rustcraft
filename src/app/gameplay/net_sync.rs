//! Synchronizacja stanu gry z serwerem (pakiety gracza, chunki, portale, pogoda oraz encje autorytatywne).

use crate::core::math::Vec3;

use super::super::{AppOutput, GameState, RustCraftApp};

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

    pub(super) fn sync_playing_network(&mut self, dt: f32, out: &mut AppOutput) {
        let network_block_changes = self.world.take_network_changes().collect::<Vec<_>>();
        let desired_vd = self.settings.render_distance.clamp(2, 16) as u8;
        let active_dim = self.world.active_dimension.to_u8();

        if self.net_client.is_some() {
            let mut events = std::mem::take(&mut self.pending_network_events);
            let mut local_id = None;
            let mut remote_hurt_positions = Vec::new();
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
                events.extend(client.update(dt));
                if client.is_connected
                    && client.last_sent_hotbar_slot != self.player.selected_hotbar_slot
                {
                    client.send_select_hotbar_slot(self.player.selected_hotbar_slot);
                }
                for &(pos, block) in &network_block_changes {
                    client.send_block_change(pos.x, pos.y, pos.z, block, active_dim);
                }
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

            let mut should_disconnect = None;
            let mut pending_mods = Vec::new();
            let mut received_player_data = None;
            let mut received_inventory_sync = None;
            for ev in events {
                use crate::features::net::protocol::ServerPacket;
                use crate::net::NetworkEvent;
                let pkt = match ev {
                    NetworkEvent::BlockChanged { x, y, z, block, dimension } => {
                        Some(ServerPacket::BlockChange { x, y, z, block, dimension })
                    }
                    NetworkEvent::ChunkData { dimension, cx, cz, compressed } => {
                        if self.world.is_remote_world {
                            let dim = crate::world::DimensionId::from_u8(dimension);
                            if let Err(err) = self.world.apply_network_chunk(dim, cx, cz, &compressed) {
                                crate::log_warn!(
                                    "NETWORK",
                                    "Failed to apply streamed chunk ({}, {}): {}",
                                    cx,
                                    cz,
                                    err
                                );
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
                    NetworkEvent::Teleport { x, y, z, dimension } => {
                        Some(ServerPacket::Teleport { x, y, z, dimension })
                    }
                    NetworkEvent::PlayerVitalsSync {
                        health, max_health, hunger, max_hunger, saturation, exhaustion, air,
                        max_air, death_cause,
                    } => Some(ServerPacket::PlayerVitalsSync {
                        health, max_health, hunger, max_hunger, saturation, exhaustion, air,
                        max_air, death_cause,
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
                        dimension, kind, x, y, z, chest, furnace,
                    } => Some(ServerPacket::ContainerSync {
                        dimension, kind, x, y, z, chest, furnace,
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
                    NetworkEvent::GrantItem { block, count, durability } => {
                        Some(ServerPacket::GrantItem { block, count, durability })
                    }
                    NetworkEvent::InventorySync { inv } => {
                        received_inventory_sync = Some(inv);
                        None
                    }
                    NetworkEvent::CommandEffect { effect, amplifier, duration } => {
                        Some(ServerPacket::PlayerCommandEffect { effect, amplifier, duration })
                    }
                    NetworkEvent::WeatherSync { weather } => {
                        Some(ServerPacket::WeatherSync { weather })
                    }
                    NetworkEvent::Connected { .. } | NetworkEvent::PlayerState { .. } => None,
                };
                if let Some(pkt) = pkt {
                    self.apply_server_packet(pkt, local_id, out);
                }
            }
            for pos in remote_hurt_positions {
                self.particles.spawn_mob_hit(pos);
            }
            if !pending_mods.is_empty() {
                self.sync_server_mods(pending_mods);
            }
            if let Some(reason) = should_disconnect {
                self.handle_multiplayer_disconnect(reason);
                out.request_release_mouse = true;
            }
            if self.is_multiplayer {
                if let Some(data) = received_player_data {
                    match data {
                        Some(data) => self.apply_multiplayer_player_data(data),
                        None => {
                            let data = self.multiplayer_player_data();
                            if let Some(client) = &mut self.net_client {
                                client.send_player_data(data, true);
                            }
                        }
                    }
                }
            }
            if let Some(inv) = received_inventory_sync {
                self.apply_inventory_sync(inv);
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
            for (pos, block) in network_block_changes {
                session.send_block_change(pos.x, pos.y, pos.z, block, active_dim);
            }
            let local_events = session.tick(dt);
            self.apply_local_session_events(local_events, out);
        }

        if matches!(self.state, GameState::Playing) && self.net_client.is_some() {
            let data = self.multiplayer_player_data();
            if let Some(client) = &mut self.net_client {
                client.send_player_data(data, false);
            }
        }
    }
}
