//! Rdzeń autorytatywnego silnika serwera (`ServerCore`, `ServerPlayer`, `ServerOutgoing`).
//! Zarządza graczami, uprawnieniami, światem `ServerWorld`, streamingiem chunków i kolejką pakietów wychodzących.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::features::blocks::BlockId;
use crate::features::net::protocol::{
    ArrowEntry, ChestSnapshot, FurnaceSnapshot, MobSyncEntry, PortalLinkEntry, ServerPacket,
    WeatherSnapshot, WorldItemEntry, PrimedTntEntry,
};
use crate::features::world::{DimensionId, PortalLink, WorldGeneratorType};

use super::chunk_stream::{handle_block_change, tick_chunk_streaming};
use super::commands::execute_command;
use super::entities::{
    handle_attack_mob, handle_drop_item, handle_pickup_item, handle_spawn_mob, ServerEntities,
};
use super::entities_arrows::{handle_pickup_arrow, handle_shoot_arrow};
use super::entities_tick::tick_entities;
use super::permissions::{OpsStore, PermissionLevel};
use super::persistence::{LevelMeta, WorldPersistence};
use super::player_state::{handle_player_death, handle_player_respawn};
use super::portals::{
    handle_portal_ignite_request, portal_link_from_entry, portal_link_to_entry, portal_sync_entries,
};
use super::sim_interact::{handle_container_update, handle_interact_block};
use super::simulation::{tick_simulation, ServerSimulation};
use super::world_store::ServerWorld;

#[derive(Clone, Debug)]
pub struct ServerCoreConfig {
    pub level_seed: u32,
    pub motd: String,
    pub max_players: usize,
    pub pvp: bool,
    pub default_gamemode: u8,
    pub force_gamemode: bool,
    pub op_permission_level: PermissionLevel,
    pub allow_spawn_command: bool,
    pub difficulty: String,
    pub view_distance: u8,
    pub spawn_pos: (f32, f32, f32),
    pub level_name: String,
    pub auto_save_interval_secs: u64,
    pub skeleton_arrows_pickup: bool,
    pub arrow_despawn_seconds: f32,
}

#[derive(Clone, Debug)]
pub struct ServerPlayer {
    pub id: u32,
    pub nickname: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub dimension: u8,
    pub is_sneaking: bool,
    pub is_sprinting: bool,
    pub is_dead: bool,
    pub ping_ms: u32,
    pub gamemode: u8,
    pub permission_level: PermissionLevel,
    pub allow_fly: bool,
    pub is_host: bool,
    pub is_local: bool,
    pub view_distance: u8,
    pub spawn_point: Option<(i32, i32, i32)>,
    pub held_block: Option<BlockId>,
    pub loaded_chunks: HashSet<(DimensionId, i32, i32)>,
}

#[derive(Clone, Debug)]
pub enum ServerOutgoing {
    ToPlayer(u32, ServerPacket),
    Broadcast(ServerPacket),
    Kick { player_id: u32, reason: String },
    ConsoleLog(String),
    RequestSaveAll,
    RequestShutdown,
    LocalChunkArc {
        player_id: u32,
        dimension: u8,
        cx: i32,
        cz: i32,
        blocks: Arc<Vec<u8>>,
        biomes: Arc<[u8; 256]>,
    },
}

pub struct ServerCore {
    pub config: ServerCoreConfig,
    pub ops: OpsStore,
    pub world: ServerWorld,
    pub entities: ServerEntities,
    pub sim: ServerSimulation,
    pub players: HashMap<u32, ServerPlayer>,
    pub time_of_day: f32,
    pub weather_type: u8,
    pub weather_timer: f32,
    pub tps: f32,
    pub mspt: f32,
    pub uptime_secs: u64,
    pub modified_block_count: usize,
    pub portals: Vec<PortalLink>,
    pub next_portal_id: u32,
    pub(super) portals_dirty: bool,
    auto_save_accum: f32,
    outgoing: Vec<ServerOutgoing>,
}

impl ServerCore {
    pub fn new(
        mut config: ServerCoreConfig,
        ops: OpsStore,
        persistence: WorldPersistence,
    ) -> Self {
        let mut generator_type = WorldGeneratorType::Default;
        let mut time_of_day = 120.0;
        let mut weather_type = 0u8;
        let mut weather_timer = 900.0;

        if let Some(meta) = persistence.load_level_meta() {
            config.level_seed = meta.seed;
            config.spawn_pos = meta.spawn_pos;
            generator_type = meta.generator_type;
            time_of_day = meta.time_of_day;
            weather_type = meta.weather_type;
            weather_timer = meta.weather_timer;
        }

        let (next_portal_id, portals) = match persistence.load_portals() {
            Some((next_id, entries)) => (
                next_id.max(1),
                entries.iter().map(portal_link_from_entry).collect(),
            ),
            None => (1, Vec::new()),
        };

        let world = ServerWorld::new(config.level_seed, generator_type, persistence);
        let sim = ServerSimulation::new(config.level_seed, weather_type, weather_timer);
        Self {
            config,
            ops,
            world,
            entities: ServerEntities::new(),
            sim,
            players: HashMap::new(),
            time_of_day,
            weather_type,
            weather_timer,
            tps: 20.0,
            mspt: 0.0,
            uptime_secs: 0,
            modified_block_count: 0,
            portals,
            next_portal_id,
            portals_dirty: false,
            auto_save_accum: 0.0,
            outgoing: Vec::new(),
        }
    }

    pub fn level_meta(&self) -> LevelMeta {
        LevelMeta {
            seed: self.world.seed,
            generator_type: self.world.generator_type,
            spawn_pos: self.config.spawn_pos,
            time_of_day: self.time_of_day,
            weather_type: self.weather_type,
            weather_timer: self.weather_timer,
        }
    }

    pub fn save_world(&mut self) -> Result<usize, String> {
        let meta = self.level_meta();
        if self.portals_dirty {
            let entries: Vec<PortalLinkEntry> =
                self.portals.iter().map(portal_link_to_entry).collect();
            self.world
                .persistence
                .save_portals(self.next_portal_id, &entries)?;
            self.portals_dirty = false;
        }
        self.world.save_dirty(&meta)
    }

    pub fn tick(&mut self, dt: f32) {
        tick_chunk_streaming(self);
        tick_simulation(self, dt);
        tick_entities(self, dt);
        let interval = self.config.auto_save_interval_secs.max(5) as f32;
        self.auto_save_accum += dt;
        if self.auto_save_accum >= interval {
            self.auto_save_accum = 0.0;
            let _ = self.save_world();
            self.emit(ServerOutgoing::RequestSaveAll);
        }
    }

    pub fn add_player(
        &mut self,
        id: u32,
        nickname: String,
        saved_gamemode: Option<u8>,
        is_host: bool,
        pos: (f32, f32, f32),
        dimension: u8,
    ) -> ServerPlayer {
        let permission_level = if is_host {
            PermissionLevel::Owner
        } else {
            self.ops.level_for(&nickname)
        };
        let gamemode = if self.config.force_gamemode {
            self.config.default_gamemode.min(1)
        } else {
            saved_gamemode
                .unwrap_or(self.config.default_gamemode)
                .min(1)
        };
        let player = ServerPlayer {
            id,
            nickname,
            x: pos.0,
            y: pos.1,
            z: pos.2,
            yaw: 0.0,
            pitch: 0.0,
            dimension,
            is_sneaking: false,
            is_sprinting: false,
            is_dead: false,
            ping_ms: 0,
            gamemode,
            permission_level,
            allow_fly: gamemode == 1,
            is_host,
            is_local: false,
            view_distance: self.config.view_distance,
            spawn_point: None,
            held_block: None,
            loaded_chunks: HashSet::new(),
        };
        self.players.insert(id, player.clone());
        player
    }

    pub fn remove_player(&mut self, id: u32) -> Option<ServerPlayer> {
        self.players.remove(&id)
    }

    pub fn set_player_held_item(&mut self, id: u32, block: Option<u8>) {
        if let Some(p) = self.players.get_mut(&id) {
            p.held_block = block.map(BlockId::from_u8).filter(|b| *b != BlockId::Air);
        }
    }

    pub fn set_player_local(&mut self, id: u32, is_local: bool) {
        if let Some(p) = self.players.get_mut(&id) {
            p.is_local = is_local;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_player_pos(
        &mut self,
        id: u32,
        x: f32,
        y: f32,
        z: f32,
        yaw: f32,
        pitch: f32,
        is_sneaking: bool,
        is_sprinting: bool,
        dimension: u8,
    ) {
        if let Some(p) = self.players.get_mut(&id) {
            p.x = x;
            p.y = y;
            p.z = z;
            p.yaw = yaw;
            p.pitch = pitch;
            p.is_sneaking = is_sneaking;
            p.is_sprinting = is_sprinting;
            p.dimension = dimension;
        }
    }

    pub fn set_player_view_distance(&mut self, id: u32, chunks: u8) {
        if let Some(p) = self.players.get_mut(&id) {
            p.view_distance = chunks.clamp(2, self.config.view_distance.max(2));
        }
    }

    pub fn set_player_ping(&mut self, id: u32, ping_ms: u32) {
        if let Some(p) = self.players.get_mut(&id) {
            p.ping_ms = ping_ms;
        }
    }

    pub fn handle_block_change(
        &mut self,
        player_id: u32,
        dimension: u8,
        x: i32,
        y: i32,
        z: i32,
        block: u8,
    ) -> Result<(), &'static str> {
        handle_block_change(self, player_id, dimension, x, y, z, block)
    }

    pub fn handle_portal_ignite_request(
        &mut self,
        player_id: u32,
        dimension: u8,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<u32, &'static str> {
        handle_portal_ignite_request(self, player_id, dimension, x, y, z)
    }

    pub fn portal_sync_entries(&self) -> Vec<PortalLinkEntry> {
        portal_sync_entries(&self.portals)
    }

    pub fn is_player_dead(&self, id: u32) -> bool {
        self.players.get(&id).is_some_and(|p| p.is_dead)
    }

    pub fn player_dimension(&self, id: u32) -> Option<u8> {
        self.players.get(&id).map(|p| p.dimension)
    }

    pub fn set_player_spawn_point(&mut self, id: u32, spawn_point: Option<(i32, i32, i32)>) {
        if let Some(p) = self.players.get_mut(&id) {
            p.spawn_point = spawn_point;
        }
    }

    pub fn handle_player_death(&mut self, id: u32) -> bool {
        handle_player_death(self, id)
    }

    pub fn handle_player_respawn(&mut self, id: u32) -> Option<(f32, f32, f32, u8)> {
        handle_player_respawn(self, id)
    }

    pub fn handle_attack_mob(&mut self, pid: u32, mob_id: u32, dmg: f32) -> Result<(), &'static str> {
        handle_attack_mob(self, pid, mob_id, dmg)
    }

    pub fn handle_spawn_mob(&mut self, pid: u32, kind: u8, x: f32, y: f32, z: f32, held: Option<u8>) -> Result<u32, &'static str> {
        handle_spawn_mob(self, pid, kind, x, y, z, held)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_shoot_arrow(&mut self, pid: u32, dim: u8, x: f32, y: f32, z: f32, vx: f32, vy: f32, vz: f32, dmg: f32) -> Result<u32, &'static str> {
        handle_shoot_arrow(self, pid, dim, x, y, z, vx, vy, vz, dmg)
    }

    pub fn handle_pickup_arrow(&mut self, pid: u32, arrow_id: u32) -> bool {
        handle_pickup_arrow(self, pid, arrow_id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_drop_item(&mut self, pid: u32, dim: u8, x: f32, y: f32, z: f32, vx: f32, vy: f32, vz: f32, blk: u8, cnt: u8) -> Result<u32, &'static str> {
        handle_drop_item(self, pid, dim, x, y, z, vx, vy, vz, blk, cnt)
    }

    pub fn handle_pickup_item(&mut self, pid: u32, item_id: u32) -> bool {
        handle_pickup_item(self, pid, item_id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_container_update(&mut self, pid: u32, dim: u8, kind: u8, x: i32, y: i32, z: i32, chest: Option<ChestSnapshot>, furnace: Option<FurnaceSnapshot>) -> Result<(), &'static str> {
        handle_container_update(self, pid, dim, kind, x, y, z, chest, furnace)
    }

    pub fn handle_interact_block(&mut self, pid: u32, dim: u8, x: i32, y: i32, z: i32) -> Result<(), &'static str> {
        handle_interact_block(self, pid, dim, x, y, z)
    }

    pub fn weather_snapshot(&self) -> WeatherSnapshot { self.sim.weather_snapshot() }
    pub fn mob_snapshot_entries(&self) -> Vec<MobSyncEntry> { self.entities.mob_snapshot_entries() }
    pub fn item_sync_entries(&self) -> Vec<WorldItemEntry> { self.entities.item_sync_entries() }
    pub fn arrow_sync_entries(&self) -> Vec<ArrowEntry> { self.entities.arrow_sync_entries() }
    pub fn tnt_sync_entries(&self) -> Vec<PrimedTntEntry> { self.sim.tnt_sync_entries() }

    pub fn authoritative_gamemode(&self, id: u32) -> u8 {
        self.players
            .get(&id)
            .map_or(self.config.default_gamemode.min(1), |p| p.gamemode)
    }

    pub fn can_spawn_mob(&self, id: u32, kind: u8, held_block: Option<u8>) -> bool {
        let Some(p) = self.players.get(&id) else {
            return false;
        };
        p.gamemode == 1
            || p.permission_level >= PermissionLevel::GameMaster
            || held_block
                .and_then(|b| BlockId::from_u8(b).spawn_mob_kind())
                .is_some_and(|k| k as u8 == kind)
    }

    pub fn find_player_id_by_name(&self, name: &str) -> Option<u32> {
        self.players
            .values()
            .find(|p| p.nickname.eq_ignore_ascii_case(name))
            .map(|p| p.id)
    }

    pub fn emit(&mut self, out: ServerOutgoing) {
        self.outgoing.push(out);
    }

    pub fn send_system(&mut self, target: Option<u32>, text: impl Into<String>) {
        let text = text.into();
        match target {
            Some(player_id) => self.outgoing.push(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::ChatMessage {
                    sender: "Server".to_string(),
                    text,
                    is_system: true,
                },
            )),
            None => self
                .outgoing
                .push(ServerOutgoing::ConsoleLog(format!("[SERVER] {text}"))),
        }
    }

    pub fn send_permissions(&mut self, player_id: u32) {
        if let Some(p) = self.players.get(&player_id) {
            self.outgoing.push(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::PlayerPermissions {
                    gamemode: p.gamemode,
                    permission_level: p.permission_level.to_u8(),
                    allow_fly: p.allow_fly,
                },
            ));
        }
    }

    pub fn drain_outgoing(&mut self) -> Vec<ServerOutgoing> {
        std::mem::take(&mut self.outgoing)
    }

    pub fn execute_command(&mut self, sender_id: Option<u32>, raw_line: &str) {
        execute_command(self, sender_id, raw_line);
    }
}
