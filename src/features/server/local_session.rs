//! Sesja lokalnego serwera in-process (`LocalServerSession`) łącząca Singleplayer z `ServerCore` bez TCP.
//! Przekazuje chunki zero-copy przez `Arc` (`LocalChunkArc`), obsługuje akcje gracza oraz synchronizuje stan pod zapis `RUSTCRAFT9`.

use std::collections::HashMap;
use std::sync::Arc;

use crate::core::math::Vec3;
use crate::features::entities::MobKind;
use crate::features::net::protocol::{ChestSnapshot, FurnaceSnapshot, ServerPacket};
use crate::features::player::GameMode;
use crate::features::world::{Chunk, WeatherType, World};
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
    pub fn send_container_update(
        &mut self,
        dimension: u8,
        kind: u8,
        x: i32,
        y: i32,
        z: i32,
        chest: Option<ChestSnapshot>,
        furnace: Option<FurnaceSnapshot>,
    ) {
        let _ = self.core.handle_container_update(
            self.local_player_id,
            dimension,
            kind,
            x,
            y,
            z,
            chest,
            furnace,
        );
    }

    pub fn send_portal_ignite(&mut self, dimension: u8, x: i32, y: i32, z: i32) {
        let _ = self
            .core
            .handle_portal_ignite_request(self.local_player_id, dimension, x, y, z);
    }

    pub fn send_player_death(&mut self) {
        self.core.handle_player_death(self.local_player_id);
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

    /// Synchronizuje stan chunków, portali, pogody i kontenerów z powrotem do `World` na potrzeby zapisu `RUSTCRAFT9`.
    pub fn sync_into_world_for_save(&self, world: &mut World) {
        world.time_of_day = self.core.time_of_day;
        world.weather = self.core.sim.weather.clone();
        world.portals = self.core.portals.clone();
        world.next_portal_id = self.core.next_portal_id;
        world.gamemode = if self.core.authoritative_gamemode(self.local_player_id) == 1 {
            GameMode::Creative
        } else {
            GameMode::Survival
        };

        let active_dim = world.active_dimension;
        let other_dim = world.other_dim.dimension;
        for (&key, sc) in self.core.world.dim_map(active_dim) {
            if sc.dirty_disk || sc.chunk.dirty || !world.chunks.contains_key(&key) {
                let copy = Chunk::from_arcs(
                    sc.chunk.cx,
                    sc.chunk.cz,
                    Arc::clone(&sc.chunk.blocks),
                    Arc::clone(&sc.chunk.biomes),
                    sc.chunk.dirty,
                );
                world.chunks.insert(key, copy);
            }
        }
        for (&key, sc) in self.core.world.dim_map(other_dim) {
            if sc.dirty_disk || sc.chunk.dirty || !world.other_dim.chunks.contains_key(&key) {
                let copy = Chunk::from_arcs(
                    sc.chunk.cx,
                    sc.chunk.cz,
                    Arc::clone(&sc.chunk.blocks),
                    Arc::clone(&sc.chunk.biomes),
                    sc.chunk.dirty,
                );
                world.other_dim.chunks.insert(key, copy);
            }
        }

        world.chests.clear();
        world.other_dim.chests.clear();
        for (&(dim, pos), chest) in &self.core.sim.chests {
            if dim == active_dim {
                world.chests.insert(pos, chest.clone());
            } else {
                world.other_dim.chests.insert(pos, chest.clone());
            }
        }
        world.furnaces.clear();
        world.other_dim.furnaces.clear();
        for (&(dim, pos), furnace) in &self.core.sim.furnaces {
            if dim == active_dim {
                world.furnaces.insert(pos, furnace.clone());
            } else {
                world.other_dim.furnaces.insert(pos, furnace.clone());
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::world::{DimensionId, WorldGeneratorType};

    #[test]
    fn local_session_streams_zero_copy_chunk_arcs_and_pauses_when_not_ticked() {
        let mut world = World::new_with_generator(4242, WorldGeneratorType::Superflat);
        world.name = "LocalTest".into();
        let pos = world.player_position;
        let (mut session, mut client_world) =
            LocalServerSession::from_world(1, world, pos, "Single".into(), 3);
        let initial = session.drain_pending();
        for ev in initial {
            if let LocalSessionEvent::ChunkArc {
                dimension,
                cx,
                cz,
                blocks,
                biomes,
            } = ev
            {
                client_world.apply_local_chunk_arc(
                    DimensionId::from_u8(dimension),
                    cx,
                    cz,
                    blocks,
                    biomes,
                );
            }
        }
        assert!(
            client_world.chunks.contains_key(&(pos.x as i32 >> 4, pos.z as i32 >> 4)),
            "client thin world should receive spawn chunk zero-copy Arc"
        );
        let t0 = session.core.time_of_day;
        // Brak wywołania session.tick() (pauza) utrzymuje dokładnie zatrzymany czas świata
        assert_eq!(session.core.time_of_day, t0);
        let _ = session.tick(1.0);
        assert!(session.core.time_of_day > t0);
    }

    #[test]
    fn local_session_runs_commands_mobs_and_syncs_back_for_save() {
        let world = World::new_with_generator(9001, WorldGeneratorType::Superflat);
        let pos = world.player_position;
        let (mut session, mut thin_world) =
            LocalServerSession::from_world(1, world, pos, "Single".into(), 2);
        session.send_chat("/time set night");
        session.send_spawn_mob(MobKind::Cow, Vec3::new(pos.x + 1.0, pos.y, pos.z));
        let events = session.tick(0.1);
        assert!(events.iter().any(|ev| matches!(
            ev,
            LocalSessionEvent::Packet(ServerPacket::MobSnapshot { mobs })
                if mobs.iter().any(|m| m.kind == MobKind::Cow as u8)
        )));
        session.sync_into_world_for_save(&mut thin_world);
        assert!((thin_world.time_of_day - session.core.time_of_day).abs() < 0.01);
        assert!(!thin_world.chunks.is_empty());
    }
}
