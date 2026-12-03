//! Synchronizacja stanu gry z serwerem (pakiety gracza, chunki, portale, pogoda oraz encje autorytatywne).

use crate::core::math::{IVec3, Vec3};
use crate::world::block::BlockId;

use super::super::{AppOutput, GameState, RumbleRequest, RustCraftApp};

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
        let mut received_player_data = None;
        let mut received_inventory_sync = None;
        let mut granted_blocks = Vec::new();
        let mut received_weather_sync = None;
        let mut received_item_sync = None;
        let mut received_arrow_sync = None;
        let mut received_tnt_sync = None;
        let mut received_container_syncs = Vec::new();
        let mut received_arrow_hits = Vec::new();
        let mut received_fx_events = Vec::new();

        let desired_vd = self.settings.render_distance.clamp(2, 16) as u8;
        let active_dim = self.world.active_dimension.to_u8();
        let mut received_teleport = None;
        let mut received_portal_sync = None;
        let mut received_portal_added = Vec::new();
        let mut received_portal_removed = Vec::new();
        let mut received_death_poofs: Vec<(u8, Vec3)> = Vec::new();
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
            let mut events = std::mem::take(&mut self.pending_network_events);
            events.extend(client.update(dt));
            let mut should_disconnect = None;
            let mut pending_mods = Vec::new();
            let mut received_world_events = Vec::new();
            for ev in events {
                match ev {
                    crate::net::NetworkEvent::BlockChanged {
                        x,
                        y,
                        z,
                        block,
                        dimension,
                    } => {
                        received_world_events.push((
                            0u8,
                            dimension,
                            x,
                            y,
                            z,
                            block,
                            Vec::new(),
                        ));
                    }
                    crate::net::NetworkEvent::ChunkData {
                        dimension,
                        cx,
                        cz,
                        compressed,
                    } => {
                        received_world_events.push((1u8, dimension, cx, 0, cz, 0, compressed));
                    }
                    crate::net::NetworkEvent::ChunkUnload { dimension, cx, cz } => {
                        received_world_events.push((2u8, dimension, cx, 0, cz, 0, Vec::new()));
                    }
                    crate::net::NetworkEvent::PortalSync { portals } => {
                        received_portal_sync = Some(portals);
                    }
                    crate::net::NetworkEvent::PortalAdded { portal } => {
                        received_portal_added.push(portal);
                    }
                    crate::net::NetworkEvent::PortalRemoved { portal_id } => {
                        received_portal_removed.push(portal_id);
                    }
                    crate::net::NetworkEvent::PlayerState {
                        dimension,
                        pos: Some(pos),
                        just_died: true,
                        ..
                    } => {
                        received_death_poofs.push((dimension, pos));
                    }
                    crate::net::NetworkEvent::ChatMessage {
                        sender,
                        text,
                        is_system,
                    } => {
                        if is_system {
                            self.chat.add_info(format!("[{}] {}", sender, text));
                        } else {
                            self.chat.add_message(
                                format!("<{}> {}", sender, text),
                                crate::ui::pack_color(1.0, 1.0, 1.0),
                            );
                        }
                    }
                    crate::net::NetworkEvent::TimeSync { time_of_day } => {
                        self.world.time_of_day = time_of_day;
                    }
                    crate::net::NetworkEvent::Teleport { x, y, z, dimension } => {
                        received_teleport = Some((x, y, z, dimension));
                    }
                    crate::net::NetworkEvent::PlayerVitalsSync {
                        health,
                        max_health,
                        hunger,
                        max_hunger,
                        saturation,
                        exhaustion,
                        air,
                        max_air,
                        death_cause,
                    } => {
                        if [
                            health,
                            max_health,
                            hunger,
                            max_hunger,
                            saturation,
                            exhaustion,
                            air,
                            max_air,
                        ]
                        .iter()
                        .all(|value| value.is_finite())
                        {
                            self.player.max_health = max_health.clamp(1.0, 40.0);
                            self.player.health = health.clamp(0.0, self.player.max_health);
                            self.player.max_hunger = max_hunger.clamp(1.0, 20.0);
                            self.player.hunger = hunger.clamp(0.0, self.player.max_hunger);
                            self.player.saturation = saturation.clamp(0.0, self.player.hunger);
                            self.player.exhaustion = exhaustion.clamp(0.0, 4.0);
                            self.player.max_air = max_air.clamp(1.0, 20.0);
                            self.player.air = air.clamp(0.0, self.player.max_air);
                            if self.player.is_dead() {
                                self.death_cause =
                                    crate::features::player::DeathCause::from_u8(death_cause);
                                self.state = GameState::DeathScreen;
                                out.request_release_mouse = true;
                                self.death_hovered_btn = Some(0);
                                self.horiz_velocity = Vec3::zero();
                                self.fly_velocity = Vec3::zero();
                            }
                        }
                    }
                    crate::net::NetworkEvent::PlayerHurt {
                        victim_id,
                        attacker_id,
                        damage,
                        knockback_x,
                        knockback_z,
                    } => {
                        let is_local = client.local_id == Some(victim_id);
                        if is_local {
                            if !self.player.is_dead() && damage > 0.0 {
                                self.death_cause = crate::features::player::DeathCause::Player;
                                self.damage_tilt_timer = 0.4;
                                self.damage_tilt_dir = if knockback_x > 0.0 { -1.0 } else { 1.0 };
                                self.horiz_velocity.x += knockback_x * 8.0;
                                self.horiz_velocity.z += knockback_z * 8.0;
                                self.vertical_velocity = 3.5;
                                self.particles.spawn_mob_hit(self.camera.position);
                                self.audio
                                    .play_sound(crate::audio::SoundId::PlayerHurt, 0.9, 1.0);
                                if self.settings.vibration {
                                    self.pending_rumble = Some(RumbleRequest {
                                        strong: 0.85,
                                        weak: 0.6,
                                        duration_ms: 220,
                                    });
                                }
                                crate::log_info!(
                                    "PVP",
                                    "Player took {:.1} damage from player ID {}",
                                    damage,
                                    attacker_id
                                );
                            }
                        } else if let Some(rp) = client.remote_players.get(&victim_id) {
                            if !rp.is_dead && rp.dimension == active_dim {
                                self.particles.spawn_mob_hit(rp.pos);
                            }
                        }
                    }
                    crate::net::NetworkEvent::MobSnapshot { mobs } => {
                        if let Err(error) = self
                            .mob_manager
                            .apply_network_snapshot_for_dim(&mobs, active_dim)
                        {
                            crate::log_warn!("NETWORK", "Rejected mob snapshot: {}", error);
                        }
                    }
                    crate::net::NetworkEvent::ArrowSync { arrows } => {
                        received_arrow_sync = Some(arrows);
                    }
                    crate::net::NetworkEvent::ArrowHitPlayer {
                        damage,
                        knockback_x,
                        knockback_z,
                        ..
                    } => {
                        received_arrow_hits.push((damage, knockback_x, knockback_z));
                    }
                    crate::net::NetworkEvent::ItemSync { items } => {
                        received_item_sync = Some(items);
                    }
                    crate::net::NetworkEvent::TntSync { tnts } => {
                        received_tnt_sync = Some(tnts);
                    }
                    crate::net::NetworkEvent::ContainerSync {
                        dimension,
                        kind,
                        x,
                        y,
                        z,
                        chest,
                        furnace,
                    } => {
                        received_container_syncs.push((dimension, kind, x, y, z, chest, furnace));
                    }
                    crate::net::NetworkEvent::WorldEvent {
                        event_kind,
                        dimension,
                        x,
                        y,
                        z,
                        param,
                    } => {
                        received_fx_events.push((event_kind, dimension, x, y, z, param));
                    }
                    crate::net::NetworkEvent::PlayerDataLoaded { data } => {
                        received_player_data = Some(data);
                    }
                    crate::net::NetworkEvent::ModsSynchronized { mods } => {
                        pending_mods.extend(mods);
                    }
                    crate::net::NetworkEvent::Disconnected { reason } => {
                        should_disconnect = Some(reason);
                    }
                    crate::net::NetworkEvent::PermissionsChanged {
                        gamemode,
                        permission_level,
                        allow_fly,
                    } => {
                        self.player.gamemode = if gamemode == 1 {
                            crate::gameplay::player::GameMode::Creative
                        } else {
                            crate::gameplay::player::GameMode::Survival
                        };
                        self.permission_level = permission_level;
                        self.allow_fly = allow_fly;
                        if self.player.gamemode != crate::gameplay::player::GameMode::Creative
                            && !allow_fly
                        {
                            self.fly_mode = false;
                            self.fly_velocity = Vec3::zero();
                        }
                    }
                    crate::net::NetworkEvent::GrantItem {
                        block,
                        count,
                        durability,
                    } => {
                        let block_id = BlockId::from_u8(block);
                        if block_id != BlockId::Air && count > 0 {
                            let leftover = self.player.inventory.add_stack(
                                crate::gameplay::inventory::ItemStack::with_durability(
                                    block_id,
                                    count,
                                    durability,
                                ),
                            );
                            if count > leftover {
                                granted_blocks.push(block_id);
                            }
                            if leftover > 0 {
                                self.chat.add_error(format!(
                                    "Inventory full! Could not receive {leftover} items."
                                ));
                            }
                        }
                    }
                    crate::net::NetworkEvent::InventorySync { inv } => {
                        received_inventory_sync = Some(inv);
                    }
                    crate::net::NetworkEvent::CommandEffect {
                        effect,
                        amplifier,
                        duration,
                    } => match effect {
                        0 => {
                            self.player.health = self.player.max_health;
                            self.player.hunger = self.player.max_hunger;
                            self.player.saturation = 20.0;
                            self.player.air = self.player.max_air;
                            self.player.fire_timer = 0.0;
                        }
                        1 => {
                            self.player.health = 0.0;
                        }
                        2 => {
                            self.player.inventory.hotbar = [None; 10];
                            self.player.inventory.main = [None; 27];
                            self.player.inventory.armor = [None; 4];
                            self.player.inventory.offhand = None;
                            self.player.inventory.held_item = None;
                        }
                        3 => {
                            let dur = if duration < 0.0 { f32::INFINITY } else { duration };
                            self.player.set_jump_boost(dur, amplifier);
                        }
                        4 => {
                            self.player.clear_effects();
                        }
                        _ => {}
                    },
                    crate::net::NetworkEvent::WeatherSync { weather } => {
                        received_weather_sync = Some(weather);
                    }
                    _ => {}
                }
            }
            if client.is_connected && client.last_sent_hotbar_slot != self.player.selected_hotbar_slot {
                client.send_select_hotbar_slot(self.player.selected_hotbar_slot);
            }
            for &(pos, block) in &network_block_changes {
                client.send_block_change(pos.x, pos.y, pos.z, block, active_dim);
            }
            if !pending_mods.is_empty() {
                self.sync_server_mods(pending_mods);
            }
            if let Some(reason) = should_disconnect {
                self.handle_multiplayer_disconnect(reason);
                out.request_release_mouse = true;
            }
            for (kind, dimension, a, b, c, blk, compressed) in received_world_events {
                let dim = crate::world::DimensionId::from_u8(dimension);
                match kind {
                    0 => {
                        self.world
                            .set_network_block_in_dimension(dim, IVec3::new(a, b, c), BlockId::from_u8(blk));
                    }
                    1 if self.world.is_remote_world => {
                        if let Err(err) = self.world.apply_network_chunk(dim, a, c, &compressed) {
                            crate::log_warn!(
                                "NETWORK",
                                "Failed to apply streamed chunk ({}, {}): {}",
                                a,
                                c,
                                err
                            );
                        }
                    }
                    2 if self.world.is_remote_world => {
                        self.world.unload_network_chunk(dim, a, c);
                    }
                    _ => {}
                }
            }
        }
        if let Some(weather) = received_weather_sync {
            self.apply_weather_snapshot(weather);
        }
        if let Some(items) = received_item_sync {
            self.apply_item_sync(items);
        }
        if let Some(arrows) = received_arrow_sync {
            self.apply_arrow_sync(arrows);
        }
        if let Some(tnts) = received_tnt_sync {
            self.apply_tnt_sync(tnts);
        }
        for (dim, kind, x, y, z, chest, furnace) in received_container_syncs {
            self.apply_container_sync(dim, kind, x, y, z, chest, furnace);
        }
        for (damage, kbx, kbz) in received_arrow_hits {
            self.apply_arrow_hit_player(damage, kbx, kbz);
        }
        for (kind, dim, x, y, z, param) in received_fx_events {
            self.apply_world_event(kind, dim, x, y, z, param);
        }
        if let Some((tx, ty, tz, tdim)) = received_teleport {
            let target_dim = crate::world::DimensionId::from_u8(tdim);
            if target_dim != self.world.active_dimension {
                self.world.swap_active_dimension();
                self.renderer.swap_dimension_caches();
            }
            self.camera.position = Vec3::new(tx, ty, tz);
            self.prev_camera_pos = self.camera.position;
            self.world.player_position = self.camera.position;
        }
        if let Some(portals) = received_portal_sync {
            self.world.portals = portals
                .iter()
                .map(crate::features::server::portal_link_from_entry)
                .collect();
            let max_id = self.world.portals.iter().map(|p| p.id).max().unwrap_or(0);
            self.world.next_portal_id = self.world.next_portal_id.max(max_id + 1);
        }
        for entry in received_portal_added {
            let link = crate::features::server::portal_link_from_entry(&entry);
            self.world.portals.retain(|p| {
                p.id != link.id
                    && (self.world.is_remote_world
                        || !p.overworld.overlaps_with_margin(&link.overworld, 0, 0))
            });
            self.world.portals.push(link);
            self.world.next_portal_id = self.world.next_portal_id.max(link.id + 1);
            let center = link.frame_for(self.world.active_dimension).center();
            if (center - self.camera.position).length_sq() <= 32.0 * 32.0 {
                self.particles.spawn_portal_burst(center);
            }
        }
        for portal_id in received_portal_removed {
            self.world.portals.retain(|p| p.id != portal_id);
        }
        let current_dim = self.world.active_dimension.to_u8();
        for (dim, pos) in received_death_poofs {
            if dim == current_dim {
                self.particles.spawn_mob_death_poof(pos);
            }
        }
        if self.net_client.is_none() {
            if let Some(session) = &mut self.local_session {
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
                self.apply_local_session_events(local_events);
            }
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
        for b in granted_blocks {
            self.record_collected_item(b);
        }
        if matches!(self.state, crate::app::GameState::Playing) && self.net_client.is_some() {
            let data = self.multiplayer_player_data();
            if let Some(client) = &mut self.net_client {
                client.send_player_data(data, false);
            }
        }
    }
}
