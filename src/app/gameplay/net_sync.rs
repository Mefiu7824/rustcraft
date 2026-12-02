//! Multiplayer world-snapshot serialization and per-frame network event synchronization.
//! Mutates world blocks, entities, player hurt state, chat log, and mod sync from incoming network events.
//! Sends throttled position updates, block diffs, mob snapshots, and player persistence data.

use crate::core::math::{IVec3, Vec3};
use crate::gameplay::inventory::ItemStack;
use crate::gameplay::item::ItemEntity;
use crate::world::block::BlockId;

use super::super::{AppOutput, RumbleRequest, RustCraftApp};

impl RustCraftApp {
    pub(super) fn network_world_snapshot(&self) -> crate::net::protocol::WorldSnapshot {
        use crate::net::protocol::*;

        let network_item = |item: Option<ItemStack>| {
            item.map(|item| PlayerItemStack {
                block: item.block.to_u8(),
                count: item.count,
                durability: item.durability,
            })
        };
        let weather = &self.world.weather;
        let lightning = weather
            .active_lightning
            .iter()
            .map(|bolt| LightningEntry {
                x: bolt.pos.x,
                y: bolt.pos.y,
                z: bolt.pos.z,
                timer: bolt.timer,
                max_duration: bolt.max_duration,
                seed: bolt.seed,
            })
            .collect();

        let dim = self.world.active_dimension.to_u8();
        WorldSnapshot {
            items: self
                .items
                .iter()
                .enumerate()
                .map(|(idx, item)| WorldItemEntry {
                    id: idx as u32,
                    dimension: dim,
                    x: item.position.x,
                    y: item.position.y,
                    z: item.position.z,
                    velocity_x: item.velocity.x,
                    velocity_y: item.velocity.y,
                    velocity_z: item.velocity.z,
                    block: item.block.to_u8(),
                    count: item.count,
                    pickup_delay: item.pickup_delay,
                    age: item.age,
                })
                .collect(),
            chests: self
                .world
                .chests
                .iter()
                .map(|(pos, chest)| ChestSnapshot {
                    x: pos.x,
                    y: pos.y,
                    z: pos.z,
                    items: chest.items.map(network_item),
                })
                .collect(),
            furnaces: self
                .world
                .furnaces
                .iter()
                .map(|(pos, furnace)| FurnaceSnapshot {
                    x: pos.x,
                    y: pos.y,
                    z: pos.z,
                    input: network_item(furnace.input),
                    fuel: network_item(furnace.fuel),
                    output: network_item(furnace.output),
                    burn_time_remaining: furnace.burn_time_remaining,
                    burn_time_total: furnace.burn_time_total,
                    cook_progress: furnace.cook_progress,
                })
                .collect(),
            primed_tnts: self
                .world
                .primed_tnts
                .iter()
                .map(|tnt| PrimedTntEntry {
                    dimension: dim,
                    x: tnt.pos.x,
                    y: tnt.pos.y,
                    z: tnt.pos.z,
                    velocity_x: tnt.velocity.x,
                    velocity_y: tnt.velocity.y,
                    velocity_z: tnt.velocity.z,
                    fuse: tnt.fuse,
                })
                .collect(),
            arrows: self
                .arrows
                .iter()
                .enumerate()
                .map(|(idx, arrow)| ArrowEntry {
                    id: idx as u32,
                    dimension: dim,
                    x: arrow.position.x,
                    y: arrow.position.y,
                    z: arrow.position.z,
                    velocity_x: arrow.velocity.x,
                    velocity_y: arrow.velocity.y,
                    velocity_z: arrow.velocity.z,
                    shooter_is_player: arrow.shooter_is_player,
                    in_ground: arrow.in_ground,
                    lifetime: arrow.lifetime,
                    damage: arrow.damage,
                })
                .collect(),
            weather: WeatherSnapshot {
                current_type: match weather.current_type {
                    crate::world::WeatherType::Clear => 0,
                    crate::world::WeatherType::Rain => 1,
                    crate::world::WeatherType::Thunder => 2,
                },
                timer: weather.timer,
                rain_strength: weather.rain_strength,
                thunder_strength: weather.thunder_strength,
                lightning_timer: weather.lightning_timer,
                lightning_flash: weather.lightning_flash,
                rng_state: weather.network_rng_state(),
                active_lightning: lightning,
            },
        }
    }

    pub(super) fn apply_weather_snapshot(&mut self, weather: crate::net::protocol::WeatherSnapshot) {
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

    pub(super) fn apply_network_world_snapshot(&mut self, snapshot: crate::net::protocol::WorldSnapshot) {
        use crate::net::protocol::PlayerItemStack;

        let world_item = |item: Option<PlayerItemStack>| {
            item.map(|item| ItemStack {
                block: BlockId::from_u8(item.block),
                count: item.count,
                durability: item.durability,
            })
        };
        self.items = snapshot
            .items
            .into_iter()
            .map(|item| {
                let mut entity = ItemEntity::new(
                    Vec3::new(item.x, item.y, item.z),
                    Vec3::new(item.velocity_x, item.velocity_y, item.velocity_z),
                    BlockId::from_u8(item.block),
                    item.count,
                );
                entity.pickup_delay = item.pickup_delay;
                entity.age = item.age;
                entity
            })
            .collect();
        self.world.chests = snapshot
            .chests
            .into_iter()
            .map(|chest| {
                (
                    IVec3::new(chest.x, chest.y, chest.z),
                    crate::world::ChestData {
                        items: chest.items.map(world_item),
                    },
                )
            })
            .collect();
        self.world.furnaces = snapshot
            .furnaces
            .into_iter()
            .map(|furnace| {
                (
                    IVec3::new(furnace.x, furnace.y, furnace.z),
                    crate::world::FurnaceData {
                        input: world_item(furnace.input),
                        fuel: world_item(furnace.fuel),
                        output: world_item(furnace.output),
                        burn_time_remaining: furnace.burn_time_remaining,
                        burn_time_total: furnace.burn_time_total,
                        cook_progress: furnace.cook_progress,
                    },
                )
            })
            .collect();
        self.world.primed_tnts = snapshot
            .primed_tnts
            .into_iter()
            .map(|tnt| crate::world::PrimedTnt {
                pos: Vec3::new(tnt.x, tnt.y, tnt.z),
                velocity: Vec3::new(tnt.velocity_x, tnt.velocity_y, tnt.velocity_z),
                fuse: tnt.fuse,
            })
            .collect();
        self.arrows = snapshot
            .arrows
            .into_iter()
            .map(|arrow| {
                let mut entity = crate::gameplay::ArrowEntity::new(
                    Vec3::new(arrow.x, arrow.y, arrow.z),
                    Vec3::new(arrow.velocity_x, arrow.velocity_y, arrow.velocity_z),
                    arrow.shooter_is_player,
                    arrow.damage,
                );
                entity.in_ground = arrow.in_ground;
                entity.lifetime = arrow.lifetime;
                entity
            })
            .collect();
        self.apply_weather_snapshot(snapshot.weather);
    }

    pub(super) fn sync_playing_network(&mut self, dt: f32, out: &mut AppOutput) {
        let player_data = self.net_client.is_some().then(|| self.multiplayer_player_data());
        let network_block_changes = self.world.take_network_changes().collect::<Vec<_>>();
        let mut received_player_data = None;
        let mut received_world_snapshot = None;
        let mut received_weather_sync = None;
        let outgoing_world_snapshot = self
            .net_client
            .as_ref()
            .filter(|client| client.can_send_world_snapshot())
            .map(|_| self.network_world_snapshot());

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
                    active_dim,
                );
                client.last_move_sent = now;
            }
            let mut events = std::mem::take(&mut self.pending_network_events);
            events.extend(client.update(dt));
            let mut should_disconnect = None;
            let mut pending_mods = Vec::new();
            let mut spawned_authoritative_mob = false;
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
                    crate::net::NetworkEvent::PlayerHurt {
                        victim_id,
                        attacker_id,
                        damage,
                        knockback_x,
                        knockback_z,
                    } => {
                        let is_local = client.local_id == Some(victim_id);
                        if is_local {
                            if !self.player.is_dead() && self.player.take_damage(damage) {
                                self.damage_tilt_timer = 0.4;
                                self.damage_tilt_dir = if knockback_x > 0.0 { -1.0 } else { 1.0 };
                                self.horiz_velocity.x += knockback_x * 8.0;
                                self.horiz_velocity.z += knockback_z * 8.0;
                                self.vertical_velocity = 3.5;
                                self.particles.spawn_mob_hit(self.camera.position);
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
                        if let Err(error) = self.mob_manager.apply_network_snapshot(&mobs) {
                            crate::log_warn!("NETWORK", "Rejected mob snapshot: {}", error);
                        }
                    }
                    crate::net::NetworkEvent::MobAttack {
                        attacker_id,
                        mob_id,
                        damage,
                        direction,
                    } => {
                        if client.local_id == client.mob_authority_id
                            && client.local_id != Some(attacker_id)
                        {
                            if let Some(mob) = self
                                .mob_manager
                                .mobs
                                .iter_mut()
                                .find(|mob| mob.id == mob_id)
                            {
                                let hit_pos = mob.center_pos();
                                mob.take_damage(damage, direction);
                                self.particles.spawn_mob_hit(hit_pos);
                            }
                        }
                    }
                    crate::net::NetworkEvent::MobSpawn { kind, pos } => {
                        if client.local_id == client.mob_authority_id {
                            if let Some(kind) =
                                crate::gameplay::mob::MobKind::ALL.get(kind as usize)
                            {
                                self.mob_manager.spawn_mob(*kind, pos);
                                spawned_authoritative_mob = true;
                            } else {
                                crate::log_warn!(
                                    "NETWORK",
                                    "Rejected mob spawn with unknown kind {}",
                                    kind
                                );
                            }
                        }
                    }
                    crate::net::NetworkEvent::WorldSnapshot { snapshot } => {
                        received_world_snapshot = Some(snapshot);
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
                    crate::net::NetworkEvent::GrantItem { block, count, .. } => {
                        let block_id = BlockId::from_u8(block);
                        if block_id != BlockId::Air && count > 0 {
                            let leftover = self.player.inventory.add_item(block_id, count);
                            if leftover > 0 {
                                self.chat.add_error(format!(
                                    "Inventory full! Could not receive {leftover} items."
                                ));
                            }
                        }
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
            if spawned_authoritative_mob {
                client.send_mob_snapshot_now(&self.mob_manager);
            } else {
                client.send_mob_snapshot(&self.mob_manager);
            }
            if let Some(snapshot) = outgoing_world_snapshot {
                client.send_world_snapshot(snapshot);
            }
            for (pos, block) in network_block_changes {
                client.send_block_change(pos.x, pos.y, pos.z, block, active_dim);
            }
            if let Some(data) = player_data.clone() {
                client.send_player_data(data, false);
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
        if let Some(snapshot) = received_world_snapshot {
            self.apply_network_world_snapshot(snapshot);
        }
        if let Some(weather) = received_weather_sync {
            self.apply_weather_snapshot(weather);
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
        if self.is_multiplayer {
            if let Some(data) = received_player_data {
                match data {
                    Some(data) => self.apply_multiplayer_player_data(data),
                    None => {
                        if let (Some(client), Some(data)) = (&mut self.net_client, player_data) {
                            client.send_player_data(data, true);
                        }
                    }
                }
            }
        }
    }
}
