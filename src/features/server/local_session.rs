//! Sesja lokalnego serwera in-process (`LocalServerSession`) łącząca Singleplayer z `ServerCore` bez TCP.
//! Przekazuje chunki zero-copy przez `Arc` (`LocalChunkArc`), obsługuje akcje gracza oraz synchronizuje stan pod zapis `RUSTCRAFT9`.

use std::collections::HashMap;
use std::sync::Arc;

use crate::core::math::Vec3;
use crate::features::entities::MobKind;
use crate::features::net::protocol::{
    ChestSnapshot, FurnaceSnapshot, InventorySnapshot, PlayerData, ServerPacket,
};
use crate::features::world::{WeatherType, World};
use crate::platform::system::monotonic_seconds;

use super::core::{ServerCore, ServerCoreConfig, ServerOutgoing};
use super::permissions::{OpsStore, PermissionLevel};
use super::persistence::WorldPersistence;

/// Zdarzenie zwracane do klienta z sesji lokalnej `ServerCore` (zero-copy chunki lub pakiety stanu).
pub enum LocalSessionEvent {
    Packet(ServerPacket),
    ChunkArc {
        dimension: u8,
        cx: i32,
        cz: i32,
        blocks: Arc<Vec<u8>>,
        biomes: Arc<[u8; 256]>,
    },
}

/// Wewnątrzprocesowa sesja Singleplayera oparta bezpośrednio o `ServerCore`.
pub struct LocalServerSession {
    pub core: ServerCore,
    pub local_player_id: u32,
    pub save_slot: u8,
    pub last_view_distance: u8,
    pickup_cooldowns: HashMap<(u8, u32), f64>,
    pending_events: Vec<LocalSessionEvent>,
}

impl LocalServerSession {
    pub fn from_world(
        save_slot: u8,
        mut loaded_world: World,
        start_pos: Vec3,
        nickname: String,
        view_distance: u8,
        initial_inv: InventorySnapshot,
    ) -> (Self, World) {
        let active_dim = loaded_world.active_dimension;
        let other_dim = loaded_world.other_dim.dimension;
        let time_of_day = loaded_world.time_of_day;
        let weather = loaded_world.weather.clone();
        let portals = std::mem::take(&mut loaded_world.portals);
        let next_portal_id = loaded_world.next_portal_id.max(1);
        let active_chests = std::mem::take(&mut loaded_world.chests);
        let active_furnaces = std::mem::take(&mut loaded_world.furnaces);
        let other_chests = std::mem::take(&mut loaded_world.other_dim.chests);
        let other_furnaces = std::mem::take(&mut loaded_world.other_dim.furnaces);

        let seed = loaded_world.seed;
        let world_name = loaded_world.name.clone();
        let gamemode = loaded_world.gamemode;
        let generator_type = loaded_world.generator_type;
        let saved_player = loaded_world.saved_player.clone();
        let view_dist = view_distance.clamp(2, 32);

        let cfg = ServerCoreConfig {
            level_seed: seed,
            motd: String::new(),
            max_players: 8,
            pvp: true,
            default_gamemode: gamemode as u8,
            force_gamemode: false,
            op_permission_level: PermissionLevel::Owner,
            allow_spawn_command: true,
            difficulty: "normal".to_string(),
            view_distance: view_dist,
            spawn_pos: (start_pos.x, start_pos.y, start_pos.z),
            level_name: world_name.clone(),
            auto_save_interval_secs: 300,
            skeleton_arrows_pickup: true,
            arrow_despawn_seconds: 30.0,
        };
        let mut core = ServerCore::new(
            cfg,
            OpsStore::memory(PermissionLevel::Owner),
            WorldPersistence::Memory,
        );
        core.time_of_day = time_of_day;
        core.sim.weather = weather;
        core.weather_type = match core.sim.weather.current_type {
            WeatherType::Clear => 0,
            WeatherType::Rain => 1,
            WeatherType::Thunder => 2,
        };
        core.weather_timer = core.sim.weather.timer;
        core.portals = portals;
        core.next_portal_id = next_portal_id;
        for (pos, chest) in active_chests {
            core.sim.chests.insert((active_dim, pos), chest);
        }
        for (pos, furnace) in active_furnaces {
            core.sim.furnaces.insert((active_dim, pos), furnace);
        }
        for (pos, chest) in other_chests {
            core.sim.chests.insert((other_dim, pos), chest);
        }
        for (pos, furnace) in other_furnaces {
            core.sim.furnaces.insert((other_dim, pos), furnace);
        }

        core.world.hydrate_from_loaded_world(loaded_world);
        core.world
            .pregenerate_spawn((start_pos.x, start_pos.y, start_pos.z), 2);

        let local_id = 1u32;
        core.add_player(
            local_id,
            nickname,
            Some(gamemode as u8),
            true,
            (start_pos.x, start_pos.y, start_pos.z),
            active_dim.to_u8(),
        );
        core.set_player_local(local_id, true);
        core.set_player_view_distance(local_id, view_dist);
        core.hydrate_player_inventory_from_snapshot(local_id, &initial_inv);
        if let Some(data) = saved_player.as_ref() {
            core.hydrate_player_vitals_from_saved(local_id, data);
        }
        let init_inv_snap = core.player_inventory_snapshot(local_id).unwrap_or(initial_inv);
        core.tick(0.0);

        let mut thin_world = World::new_client(active_dim);
        thin_world.seed = seed;
        thin_world.name = world_name;
        thin_world.gamemode = gamemode;
        thin_world.generator_type = generator_type;
        thin_world.player_position = start_pos;
        thin_world.time_of_day = time_of_day;
        thin_world.saved_player = saved_player;
        thin_world.weather = core.sim.weather.clone();
        thin_world.portals = core.portals.clone();
        thin_world.next_portal_id = core.next_portal_id;

        let mut pending_events = vec![
            LocalSessionEvent::Packet(ServerPacket::InventorySync { inv: init_inv_snap }),
            LocalSessionEvent::Packet(ServerPacket::PortalSync {
                portals: core.portal_sync_entries(),
            }),
            LocalSessionEvent::Packet(ServerPacket::WeatherSync {
                weather: core.weather_snapshot(),
            }),
            LocalSessionEvent::Packet(ServerPacket::TimeSync {
                time_of_day: core.time_of_day,
            }),
            LocalSessionEvent::Packet(ServerPacket::MobSnapshot {
                mobs: core.mob_snapshot_entries(),
            }),
            LocalSessionEvent::Packet(ServerPacket::ItemSync {
                items: core.item_sync_entries(),
            }),
            LocalSessionEvent::Packet(ServerPacket::ArrowSync {
                arrows: core.arrow_sync_entries(),
            }),
            LocalSessionEvent::Packet(ServerPacket::TntSync {
                tnts: core.tnt_sync_entries(),
            }),
        ];
        let drained = drain_core_to_local(&mut core, local_id);
        pending_events.extend(drained);

        let session = Self {
            core,
            local_player_id: local_id,
            save_slot,
            last_view_distance: view_dist,
            pickup_cooldowns: HashMap::new(),
            pending_events,
        };
        (session, thin_world)
    }

    pub fn tick(&mut self, dt: f32) -> Vec<LocalSessionEvent> {
        self.core.tick(dt);
        let mut events = std::mem::take(&mut self.pending_events);
        events.extend(drain_core_to_local(&mut self.core, self.local_player_id));
        events
    }

    pub fn drain_pending(&mut self) -> Vec<LocalSessionEvent> {
        let mut events = std::mem::take(&mut self.pending_events);
        events.extend(drain_core_to_local(&mut self.core, self.local_player_id));
        events
    }

    pub fn send_position(
        &mut self,
        pos: Vec3,
        yaw: f32,
        pitch: f32,
        is_sneaking: bool,
        is_sprinting: bool,
        is_blocking: bool,
        dimension: u8,
    ) {
        self.core.update_player_pos(
            self.local_player_id,
            pos.x,
            pos.y,
            pos.z,
            yaw,
            pitch,
            is_sneaking,
            is_sprinting,
            is_blocking,
            dimension,
        );
    }

    pub fn send_view_distance(&mut self, chunks: u8) {
        self.last_view_distance = chunks;
        self.core.set_player_view_distance(self.local_player_id, chunks);
    }

    pub fn send_block_change(&mut self, x: i32, y: i32, z: i32, block: u8, dimension: u8) {
        let _ = self
            .core
            .handle_block_change(self.local_player_id, dimension, x, y, z, block);
    }

    pub fn send_chat(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if trimmed.starts_with('/') {
            self.core.execute_command(Some(self.local_player_id), trimmed);
        } else {
            let sender = self
                .core
                .players
                .get(&self.local_player_id)
                .map_or_else(|| "Player".to_string(), |p| p.nickname.clone());
            self.pending_events
                .push(LocalSessionEvent::Packet(ServerPacket::ChatMessage {
                    sender,
                    text: trimmed.to_string(),
                    is_system: false,
                }));
        }
    }

    pub fn send_attack_mob(&mut self, mob_id: u32, damage: f32) {
        let _ = self.core.handle_attack_mob(self.local_player_id, mob_id, damage);
    }

    pub fn send_spawn_mob(&mut self, kind: MobKind, pos: Vec3) {
        let _ = self
            .core
            .handle_spawn_mob(self.local_player_id, kind as u8, pos.x, pos.y, pos.z, None);
    }

    pub fn send_shoot_arrow(&mut self, dim: u8, pos: Vec3, vel: Vec3, damage: f32) {
        let _ = self.core.handle_shoot_arrow(
            self.local_player_id,
            dim,
            pos.x,
            pos.y,
            pos.z,
            vel.x,
            vel.y,
            vel.z,
            damage,
        );
    }

    pub fn send_pickup_arrow(&mut self, arrow_id: u32) {
        if self.allow_pickup(1, arrow_id) {
            self.core.handle_pickup_arrow(self.local_player_id, arrow_id);
        }
    }

    pub fn send_drop_item(&mut self, dim: u8, pos: Vec3, vel: Vec3, block: u8, count: u8) {
        let _ = self.core.handle_drop_item(
            self.local_player_id,
            dim,
            pos.x,
            pos.y,
            pos.z,
            vel.x,
            vel.y,
            vel.z,
            block,
            count,
        );
    }

    pub fn send_pickup_item(&mut self, item_id: u32) {
        if self.allow_pickup(0, item_id) {
            self.core.handle_pickup_item(self.local_player_id, item_id);
        }
    }

    pub fn send_interact_block(&mut self, dimension: u8, x: i32, y: i32, z: i32) {
        let _ = self
            .core
            .handle_interact_block(self.local_player_id, dimension, x, y, z);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn send_container_action(
        &mut self,
        dimension: u8,
        kind: u8,
        x: i32,
        y: i32,
        z: i32,
        inv: InventorySnapshot,
        chest: Option<ChestSnapshot>,
        furnace: Option<FurnaceSnapshot>,
    ) {
        let _ = self.core.handle_container_action(
            self.local_player_id,
            dimension,
            kind,
            x,
            y,
            z,
            inv,
            chest,
            furnace,
        );
    }

    pub fn send_select_hotbar_slot(&mut self, slot: u8) {
        let _ = self.core.handle_select_hotbar_slot(self.local_player_id, slot);
    }

    pub fn apply_inventory_layout(&mut self, data: &PlayerData) {
        let _ = self.core.apply_client_inventory_layout(self.local_player_id, data);
    }

    pub fn send_start_mining(&mut self, dimension: u8, x: i32, y: i32, z: i32) {
        let _ = self
            .core
            .handle_start_mining(self.local_player_id, dimension, x, y, z);
    }

    pub fn send_craft_recipe(&mut self, grid_size: u8, pattern: &[u8], times: u8) {
        let _ = self
            .core
            .handle_craft_recipe(self.local_player_id, grid_size, pattern, times);
    }

    pub fn send_interact_mob(&mut self, mob_id: u32) {
        let _ = self.core.handle_interact_mob(self.local_player_id, mob_id);
    }

    pub fn send_villager_trade(&mut self, mob_id: u32, trade_idx: u8) {
        let _ = self
            .core
            .handle_villager_trade(self.local_player_id, mob_id, trade_idx);
    }

    pub fn send_fishing_action(&mut self, action: u8, dimension: u8, x: f32, y: f32, z: f32) {
        let _ = self
            .core
            .handle_fishing_action(self.local_player_id, action, dimension, x, y, z);
    }

    pub fn send_consume_held_item(&mut self) {
        let _ = self.core.handle_consume_held_item(self.local_player_id);
    }

    pub fn send_portal_ignite(&mut self, dimension: u8, x: i32, y: i32, z: i32) {
        let _ = self
            .core
            .handle_portal_ignite_request(self.local_player_id, dimension, x, y, z);
    }

    pub fn send_player_death(&mut self, cause: crate::features::player::DeathCause) {
        self.core.handle_player_death(self.local_player_id, cause);
    }

    pub fn send_player_respawn(&mut self) {
        self.core.handle_player_respawn(self.local_player_id);
    }

    fn allow_pickup(&mut self, kind: u8, id: u32) -> bool {
        let now = monotonic_seconds();
        self.pickup_cooldowns.retain(|_, ts| now - *ts < 1.0);
        if self
            .pickup_cooldowns
            .get(&(kind, id))
            .is_some_and(|ts| now - *ts < 0.25)
        {
            return false;
        }
        self.pickup_cooldowns.insert((kind, id), now);
        true
    }
}

fn drain_core_to_local(core: &mut ServerCore, local_id: u32) -> Vec<LocalSessionEvent> {
    let mut out = Vec::new();
    for ev in core.drain_outgoing() {
        match ev {
            ServerOutgoing::LocalChunkArc {
                player_id,
                dimension,
                cx,
                cz,
                blocks,
                biomes,
            } if player_id == local_id => {
                out.push(LocalSessionEvent::ChunkArc {
                    dimension,
                    cx,
                    cz,
                    blocks,
                    biomes,
                });
            }
            ServerOutgoing::ToPlayer(pid, pkt) if pid == local_id => {
                out.push(LocalSessionEvent::Packet(pkt));
            }
            ServerOutgoing::Broadcast(pkt) => {
                out.push(LocalSessionEvent::Packet(pkt));
            }
            _ => {}
        }
    }
    out
}
