//! Rdzeń autorytatywnego silnika serwera (`ServerCore`, `ServerPlayer`, `ServerOutgoing`).
//! Zarządza graczami, uprawnieniami, światem `ServerWorld`, streamingiem chunków i kolejką pakietów wychodzących.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{
    ArrowEntry, MobSyncEntry, PlayerData, PlayerPosUpdate, PortalLinkEntry, PrimedTntEntry,
    ServerPacket, WeatherSnapshot, WorldItemEntry,
};
use crate::features::player::{
    AchievementProgress, DeathCause, Inventory, ItemStack, QuestProgress, RecipeBook,
};
use crate::features::world::{DimensionId, PortalLink, WorldGeneratorType};

use super::bans::BanStore;
use super::chunk_stream::{handle_block_change, tick_chunk_streaming};
use super::commands::execute_command;
use super::commands_locate::{tick_locate_jobs, ActiveLocateJob};
use super::entities::{
    handle_attack_mob, handle_drop_item, handle_pickup_item, handle_spawn_mob, ServerEntities,
};
use super::entities_arrows::{handle_pickup_arrow, handle_shoot_arrow};
use super::entities_tick::{box_collides_server_world, tick_entities};
use super::permissions::{OpsStore, PermissionLevel};
use super::persistence::{LevelMeta, WorldPersistence};
use super::player_state::{
    apply_player_damage, handle_attack_player, handle_player_death, handle_player_respawn,
    tick_player_vitals,
};
use super::portals::{
    handle_portal_ignite_request, portal_link_from_entry, portal_link_to_entry, portal_sync_entries,
};
use super::replication::{flush_replication, PlayerDirty, ReplicationHub};
use super::sim_interact::handle_interact_block;
use super::simulation::{tick_simulation, ServerSimulation};
use super::world_store::ServerWorld;
use super::worldmap_stream::tick_worldmap_streaming;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnticheatConfig {
    pub enabled: bool,
    pub airborne_tolerance: f32,
    pub speed_tolerance: f32,
    pub max_packets_per_second: u16,
    pub max_world_actions_per_second: u16,
}

impl Default for AnticheatConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            airborne_tolerance: 1.0,
            speed_tolerance: 1.0,
            max_packets_per_second: 240,
            max_world_actions_per_second: 80,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ServerCoreConfig {
    pub level_seed: u32,
    pub motd: String,
    pub welcome_message: String,
    pub max_players: usize,
    pub pvp: bool,
    pub default_gamemode: u8,
    pub force_gamemode: bool,
    pub op_permission_level: PermissionLevel,
    pub op_password_required: bool,
    pub enforce_passwords: bool,
    pub allow_spawn_command: bool,
    pub allow_back_command: bool,
    pub allow_tpa_command: bool,
    pub difficulty: String,
    pub view_distance: u8,
    pub spawn_pos: (f32, f32, f32),
    pub spawn_protection: u16,
    pub spawn_protection_pvp: bool,
    pub pause_should_stop_player: bool,
    pub level_name: String,
    pub auto_save_interval_secs: u64,
    pub skeleton_arrows_pickup: bool,
    pub arrow_despawn_seconds: f32,
    pub spawn_mobs: bool,
    pub enable_villager_trading: bool,
    pub enable_weather: bool,
    pub do_daylight_cycle: bool,
    pub enable_explosions: bool,
    pub enable_rether: bool,
    pub enable_quests: bool,
    pub enable_minimap: bool,
    pub enable_worldmap: bool,
    pub worldmap_full_visibility: bool,
    pub worldmap_max_zoom_out: u8,
    pub worldmap_max_tiles_per_sec: u16,
    pub worldmap_max_bandwidth_kbps: u32,
    pub enable_death_messages: bool,
    pub sleep_percentage: u8,
    pub world_border: crate::core::WorldBorder,
    pub nametag_distance: f32,
    pub show_player_health: bool,
    pub anticheat: AnticheatConfig,
}

impl Default for ServerCoreConfig {
    fn default() -> Self {
        Self {
            level_seed: 133742,
            motd: String::new(),
            welcome_message: String::new(),
            max_players: 20,
            pvp: true,
            default_gamemode: 0,
            force_gamemode: false,
            op_permission_level: PermissionLevel::Owner,
            op_password_required: true,
            enforce_passwords: false,
            allow_spawn_command: false,
            allow_back_command: false,
            allow_tpa_command: false,
            difficulty: "normal".to_string(),
            view_distance: 8,
            spawn_pos: (8.5, 65.0, 8.5),
            spawn_protection: 16,
            spawn_protection_pvp: false,
            pause_should_stop_player: false,
            level_name: "world".to_string(),
            auto_save_interval_secs: 60,
            skeleton_arrows_pickup: true,
            arrow_despawn_seconds: 30.0,
            spawn_mobs: true,
            enable_villager_trading: true,
            enable_weather: true,
            do_daylight_cycle: true,
            enable_explosions: true,
            enable_rether: true,
            enable_quests: true,
            enable_minimap: true,
            enable_worldmap: true,
            worldmap_full_visibility: false,
            worldmap_max_zoom_out: 3,
            worldmap_max_tiles_per_sec: 16,
            worldmap_max_bandwidth_kbps: 128,
            enable_death_messages: true,
            sleep_percentage: 50,
            world_border: crate::core::WorldBorder::default(),
            nametag_distance: 100.0,
            show_player_health: false,
            anticheat: AnticheatConfig::default(),
        }
    }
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
    pub world_id: u16,
    pub is_sneaking: bool,
    pub is_sprinting: bool,
    pub is_blocking: bool,
    pub is_dead: bool,
    pub death_cause: DeathCause,
    pub health: f32,
    pub max_health: f32,
    pub hunger: f32,
    pub max_hunger: f32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub air: f32,
    pub max_air: f32,
    pub invulnerability_timer: f32,
    pub attack_cooldown: f32,
    pub jump_boost_amplifier: Option<u8>,
    pub jump_boost_timer: f32,
    pub starvation_timer: f32,
    pub heal_timer: f32,
    pub fire_timer: f32,
    pub fire_damage_timer: f32,
    pub drowning_timer: f32,
    pub lava_timer: f32,
    pub cactus_timer: f32,
    pub void_timer: f32,
    pub fall_distance: f32,
    pub last_tick_x: f32,
    pub last_tick_y: f32,
    pub last_tick_z: f32,
    pub ping_ms: u32,
    pub gamemode: u8,
    pub permission_level: PermissionLevel,
    pub allow_fly: bool,
    pub god_mode: bool,
    pub is_host: bool,
    pub is_local: bool,
    pub view_distance: u8,
    pub spawn_point: Option<(i32, i32, i32)>,
    pub last_back_location: Option<(f32, f32, f32, u8)>,
    pub is_sleeping: bool,
    pub sleep_bed_pos: Option<IVec3>,
    pub inventory: Inventory,
    pub quest_progress: QuestProgress,
    pub achievement_progress: AchievementProgress,
    pub witnessed_night: bool,
    pub died_during_night: bool,
    pub selected_hotbar_slot: u8,
    pub cursor_item: Option<ItemStack>,
    pub mining_state: Option<(DimensionId, IVec3, f64)>,
    pub last_break_stage: Option<(DimensionId, IVec3, u8)>,
    pub last_attacker_name: Option<String>,
    pub last_attacker_timer: f32,
    pub last_spawn_protect_notice: f64,
    pub last_border_notice: f64,
    pub fishing_cast_time: Option<f64>,
    pub last_bow_shot_time: f64,
    pub loaded_chunks: HashSet<(DimensionId, i32, i32)>,
    pub explored_chunks: HashSet<(DimensionId, i32, i32)>,
    pub worldmap_tile_tokens: f32,
    pub worldmap_byte_tokens: f32,
    pub worldmap_pending_tiles: VecDeque<(DimensionId, u8, i32, i32)>,
    pub dirty: PlayerDirty,
    pub inv_rev: u32,
    pub vitals_rev: u32,
    pub last_move_sim_time: f64,
    pub horizontal_move_budget: f32,
    pub vertical_move_budget: f32,
    pub last_safe_pos: (f32, f32, f32),
    pub airborne_since_sim_time: Option<f64>,
    pub airborne_start_y: f32,
    pub airborne_violations: u8,
    pub next_teleport_id: u32,
    pub pending_teleport_id: Option<u32>,
    pub pending_teleport_since: f64,
    pub knockback_grace_until: f64,
    /// Per-server OP key provided by the client during challenge-response login (if any).
    pub op_key: Option<[u8; 32]>,
    pub skin_hash: Option<[u8; 32]>,
    pub last_skin_upload_time: f64,
    pub last_replicated_equipment: [u8; 6],
    pub last_replicated_health: (u16, u16),
    pub eating_food: u8,
    pub action_window_start: f64,
    pub action_burst_count: u16,
    pub flood_strikes: u8,
}

impl ServerPlayer {
    pub fn held_block(&self) -> Option<BlockId> {
        let slot = self.selected_hotbar_slot as usize;
        self.inventory
            .hotbar
            .get(slot)
            .copied()
            .flatten()
            .map(|s| s.block)
    }

    /// Returns compact wire IDs `[main_hand, offhand, helmet, chest, legs, boots]`.
    pub fn visible_equipment(&self) -> [u8; 6] {
        let encode = |stack: Option<ItemStack>| -> u8 {
            stack
                .filter(|s| s.count > 0 && s.block != BlockId::Air)
                .map_or(0, |s| s.block.to_u8())
        };
        let slot = (self.selected_hotbar_slot as usize).min(9);
        [
            encode(self.inventory.hotbar[slot]),
            encode(self.inventory.offhand),
            encode(self.inventory.armor[0]),
            encode(self.inventory.armor[1]),
            encode(self.inventory.armor[2]),
            encode(self.inventory.armor[3]),
        ]
    }
}

#[derive(Clone, Debug)]
pub enum ServerOutgoing {
    ToPlayer(u32, ServerPacket),
    Broadcast(ServerPacket),
    Kick {
        player_id: u32,
        reason: String,
    },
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
        fluid_meta: Option<Arc<Vec<u8>>>,
    },
}

pub struct ServerCore {
    pub config: ServerCoreConfig,
    pub ops: OpsStore,
    pub bans: BanStore,
    pub world: ServerWorld,
    pub worlds: super::worlds::WorldRegistry,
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
    pub(super) retired_portals: Vec<PortalLink>,
    pub next_portal_id: u32,
    pub recipe_book: RecipeBook,
    pub replication: ReplicationHub,
    pub sim_time: f64,
    pub pending_pos_updates: Vec<PlayerPosUpdate>,
    pub(super) portals_dirty: bool,
    pub(super) active_locate_jobs: HashMap<Option<u32>, ActiveLocateJob>,
    pub(super) locate_cooldowns: HashMap<u32, f64>,
    pub(super) tpa_requests: Vec<super::commands_tpa::TpaRequest>,
    pub skin_cache: HashMap<[u8; 32], super::skins::CachedServerSkin>,
    pub api: super::api::ServerApiState,
    pub scripts: Option<Box<crate::features::scripting::ScriptHost>>,
    pub(super) api_call_depth: u8,
    pub auth_failures: HashMap<String, (u32, f64)>,
    auto_save_accum: f32,
    outgoing: Vec<ServerOutgoing>,
}

impl ServerCore {
    pub fn new(mut config: ServerCoreConfig, ops: OpsStore, persistence: WorldPersistence) -> Self {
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

        let (loaded_chests, loaded_furnaces) = persistence.load_containers();
        let loaded_entities = persistence.load_entities();
        let script_data_dir = match &persistence {
            WorldPersistence::Directory(dir) => Some(dir.join("script_data")),
            WorldPersistence::SaveSlot(_) | WorldPersistence::Memory => None,
        };
        let mut worlds = super::worlds::WorldRegistry::new();
        if let WorldPersistence::Directory(dir) = &persistence {
            worlds.add_schematic_dir(dir.join("schematics"));
        }
        let world = ServerWorld::new(config.level_seed, generator_type, persistence);
        let mut sim = ServerSimulation::new(config.level_seed, weather_type, weather_timer);
        sim.chests = loaded_chests;
        sim.furnaces = loaded_furnaces;
        let mut entities = ServerEntities::new();
        entities.restore_saved_entities(&loaded_entities);
        let mut recipe_book = RecipeBook::new();
        crate::features::modding::ModManager::load_mods(&mut recipe_book);
        Self {
            config,
            ops,
            bans: BanStore::memory(),
            world,
            worlds,
            entities,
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
            retired_portals: Vec::new(),
            next_portal_id,
            recipe_book,
            replication: ReplicationHub::default(),
            sim_time: 0.0,
            pending_pos_updates: Vec::new(),
            portals_dirty: false,
            active_locate_jobs: HashMap::new(),
            locate_cooldowns: HashMap::new(),
            tpa_requests: Vec::new(),
            skin_cache: HashMap::new(),
            api: super::api::ServerApiState::new(),
            scripts: Some(Box::new(crate::features::scripting::ScriptHost::new(
                script_data_dir,
            ))),
            api_call_depth: 0,
            auth_failures: HashMap::new(),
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

    pub fn server_features_packet(&self) -> ServerPacket {
        ServerPacket::ServerFeatures {
            enable_rether: self.config.enable_rether,
            enable_quests: self.config.enable_quests,
            enable_minimap: self.config.enable_minimap,
            enable_worldmap: self.config.enable_worldmap,
            worldmap_full_visibility: self.config.worldmap_full_visibility,
            worldmap_max_zoom_out: self.config.worldmap_max_zoom_out.min(4),
            pause_should_stop_player: self.config.pause_should_stop_player,
            enable_villager_trading: self.config.enable_villager_trading,
            spawn_protection: self.config.spawn_protection,
            world_spawn_x: self.config.spawn_pos.0.floor() as i32,
            world_spawn_z: self.config.spawn_pos.2.floor() as i32,
        }
    }

    pub fn save_world_async(&mut self) -> Result<usize, String> {
        let meta = self.level_meta();
        if self.portals_dirty {
            let entries: Vec<PortalLinkEntry> =
                self.portals.iter().map(portal_link_to_entry).collect();
            self.world
                .persistence
                .save_portals(self.next_portal_id, &entries)?;
            self.portals_dirty = false;
        }
        self.world
            .persistence
            .save_containers(&self.sim.chests, &self.sim.furnaces)?;
        let saved_entities = self.entities.to_saved_entities();
        self.world.persistence.save_entities(&saved_entities)?;
        if let Some(host) = self.scripts.as_mut() {
            let _ = host.save_stores();
        }
        self.world.save_dirty_async(&meta)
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
        self.world
            .persistence
            .save_containers(&self.sim.chests, &self.sim.furnaces)?;
        let saved_entities = self.entities.to_saved_entities();
        self.world.persistence.save_entities(&saved_entities)?;
        if let Some(host) = self.scripts.as_mut() {
            let _ = host.save_stores();
        }
        let saved = self.world.save_dirty(&meta)?;
        self.world.flush_pending_saves()?;
        Ok(saved)
    }

    pub fn load_script_package(
        &mut self,
        pkg: crate::features::scripting::ScriptPackage,
    ) -> Result<String, String> {
        let Some(host) = self.scripts.take() else {
            return Err("scripting host is unavailable".to_string());
        };
        let (host, res) = crate::features::scripting::ScriptHost::load_package(host, self, pkg);
        self.scripts = Some(host);
        res
    }

    pub fn tick(&mut self, dt: f32) {
        self.sim_time += dt.max(0.0) as f64;
        tick_chunk_streaming(self);
        tick_worldmap_streaming(self, dt);
        tick_player_vitals(self, dt);
        super::inventory_use::tick_mining_progress(self);
        tick_simulation(self, dt);
        tick_entities(self, dt);
        tick_locate_jobs(self);
        super::commands_tpa::expire_tpa_requests(self);
        let interval = self.config.auto_save_interval_secs.max(5) as f32;
        self.auto_save_accum += dt;
        if self.auto_save_accum >= interval {
            self.auto_save_accum = 0.0;
            if let Err(err) = self.save_world_async() {
                crate::server_error!("[SERVER] Periodic autosave failed: {}", err);
            }
            self.emit(ServerOutgoing::RequestSaveAll);
        }
        self.api.tick_counter = self.api.tick_counter.wrapping_add(1);
        if let Some(host) = self.scripts.take() {
            let host = crate::features::scripting::ScriptHost::tick_scripts(host, self);
            self.scripts = Some(host);
        }
        let mut tick_event = super::api::ServerEvent::ServerTick(super::api::ServerTickEvent {
            tick: self.api.tick_counter,
            dt,
        });
        let _ = self.dispatch_event(&mut tick_event);
        self.flush_api_sync();
        self.broadcast_changed_equipment();
        self.broadcast_changed_health();
        flush_replication(self);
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
            self.config.default_gamemode.min(3)
        } else {
            saved_gamemode
                .unwrap_or(self.config.default_gamemode)
                .min(3)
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
            world_id: u16::from(dimension),
            is_sneaking: false,
            is_sprinting: false,
            is_blocking: false,
            is_dead: false,
            death_cause: DeathCause::Unknown,
            health: 20.0,
            max_health: 20.0,
            hunger: 20.0,
            max_hunger: 20.0,
            saturation: 5.0,
            exhaustion: 0.0,
            air: 20.0,
            max_air: 20.0,
            invulnerability_timer: 0.0,
            attack_cooldown: 0.0,
            jump_boost_amplifier: None,
            jump_boost_timer: 0.0,
            starvation_timer: 0.0,
            heal_timer: 0.0,
            fire_timer: 0.0,
            fire_damage_timer: 0.0,
            drowning_timer: 0.0,
            lava_timer: 0.0,
            cactus_timer: 0.0,
            void_timer: 0.0,
            fall_distance: 0.0,
            last_tick_x: pos.0,
            last_tick_y: pos.1 - crate::features::physics::STANDING_EYE_OFFSET,
            last_tick_z: pos.2,
            ping_ms: 0,
            gamemode,
            permission_level,
            allow_fly: matches!(gamemode, 1 | 3),
            god_mode: false,
            is_host,
            is_local: false,
            view_distance: self.config.view_distance,
            spawn_point: None,
            last_back_location: None,
            is_sleeping: false,
            sleep_bed_pos: None,
            inventory: Inventory::new(),
            quest_progress: QuestProgress::default(),
            achievement_progress: AchievementProgress::default(),
            witnessed_night: false,
            died_during_night: false,
            selected_hotbar_slot: 0,
            cursor_item: None,
            mining_state: None,
            last_break_stage: None,
            last_attacker_name: None,
            last_attacker_timer: 0.0,
            last_spawn_protect_notice: -10.0,
            last_border_notice: -10.0,
            fishing_cast_time: None,
            last_bow_shot_time: -10.0,
            loaded_chunks: HashSet::new(),
            explored_chunks: HashSet::new(),
            worldmap_tile_tokens: self.config.worldmap_max_tiles_per_sec.clamp(1, 64) as f32,
            worldmap_byte_tokens: (self.config.worldmap_max_bandwidth_kbps.clamp(16, 2048) as f32) * 1024.0,
            worldmap_pending_tiles: VecDeque::new(),
            dirty: PlayerDirty::default(),
            inv_rev: 0,
            vitals_rev: 0,
            last_move_sim_time: self.sim_time,
            horizontal_move_budget: 2.5,
            vertical_move_budget: 2.5,
            last_safe_pos: pos,
            airborne_since_sim_time: None,
            airborne_start_y: pos.1,
            airborne_violations: 0,
            next_teleport_id: 0,
            pending_teleport_id: None,
            pending_teleport_since: 0.0,
            knockback_grace_until: 0.0,
            op_key: None,
            skin_hash: None,
            last_skin_upload_time: -100.0,
            last_replicated_equipment: [0; 6],
            last_replicated_health: (200, 200),
            eating_food: 0,
            action_window_start: self.sim_time,
            action_burst_count: 0,
            flood_strikes: 0,
        };
        self.players.insert(id, player.clone());
        player
    }

    pub fn set_player_achievement_progress(
        &mut self,
        player_id: u32,
        progress: AchievementProgress,
    ) {
        if let Some(p) = self.players.get_mut(&player_id) {
            p.achievement_progress = progress;
            p.dirty.mark(PlayerDirty::ACHIEVEMENTS);
        }
    }

    pub fn reset_player_movement_state(&mut self, player_id: u32, pos: (f32, f32, f32)) {
        let sim_time = self.sim_time;
        if let Some(p) = self.players.get_mut(&player_id) {
            let eye_offset = if p.is_sneaking {
                crate::features::physics::CROUCH_EYE_OFFSET
            } else {
                crate::features::physics::STANDING_EYE_OFFSET
            };
            p.last_move_sim_time = sim_time;
            p.horizontal_move_budget = 1.5;
            p.vertical_move_budget = 1.5;
            p.last_safe_pos = pos;
            p.airborne_since_sim_time = None;
            p.airborne_start_y = pos.1;
            p.airborne_violations = 0;
            p.fall_distance = 0.0;
            p.last_tick_x = pos.0;
            p.last_tick_y = pos.1 - eye_offset;
            p.last_tick_z = pos.2;
        }
    }

    pub fn emit_teleport(
        &mut self,
        player_id: u32,
        x: f32,
        y: f32,
        z: f32,
        dimension: u8,
    ) -> u32 {
        let sim_time = self.sim_time;
        let teleport_id = if let Some(p) = self.players.get_mut(&player_id) {
            p.next_teleport_id = p.next_teleport_id.wrapping_add(1).max(1);
            let tid = p.next_teleport_id;
            p.pending_teleport_id = Some(tid);
            p.pending_teleport_since = sim_time;
            tid
        } else {
            1
        };
        self.emit(ServerOutgoing::ToPlayer(
            player_id,
            ServerPacket::Teleport {
                x,
                y,
                z,
                dimension,
                teleport_id,
            },
        ));
        teleport_id
    }

    pub fn grant_knockback_credit(&mut self, player_id: u32, horiz: f32, vert: f32) {
        let grace_until = self.sim_time + 1.0;
        if let Some(p) = self.players.get_mut(&player_id) {
            p.horizontal_move_budget = (p.horizontal_move_budget + horiz.max(0.0)).min(12.0);
            p.vertical_move_budget = (p.vertical_move_budget + vert.max(0.0)).min(8.0);
            p.knockback_grace_until = p.knockback_grace_until.max(grace_until);
        }
    }

    pub fn push_player_pos_update(&mut self, update: PlayerPosUpdate) {
        if let Some(existing) = self
            .pending_pos_updates
            .iter_mut()
            .find(|u| u.id == update.id)
        {
            *existing = update;
        } else {
            self.pending_pos_updates.push(update);
        }
    }

    pub fn take_pending_pos_updates(&mut self) -> Vec<PlayerPosUpdate> {
        std::mem::take(&mut self.pending_pos_updates)
    }

    pub fn build_player_data(&self, id: u32) -> Option<PlayerData> {
        let p = self.players.get(&id)?;
        let mut data = PlayerData {
            x: p.x,
            y: p.y,
            z: p.z,
            health: p.health,
            max_health: p.max_health,
            hunger: p.hunger,
            max_hunger: p.max_hunger,
            saturation: p.saturation,
            exhaustion: p.exhaustion,
            air: p.air,
            selected_hotbar_slot: p.selected_hotbar_slot.min(9),
            hotbar: [None; 10],
            main: [None; 27],
            armor: [None; 4],
            offhand: None,
            spawn_point: p.spawn_point,
            dimension: p.dimension,
            gamemode: p.gamemode,
        };
        self.write_server_inventory_into_player_data(id, &mut data);
        Some(data)
    }

    pub fn remove_player(&mut self, id: u32) -> Option<ServerPlayer> {
        if let Some((nickname, is_local)) = self
            .players
            .get(&id)
            .map(|p| (p.nickname.clone(), p.is_local))
        {
            let mut quit_event = super::api::ServerEvent::PlayerQuit(super::api::PlayerQuitEvent {
                player_id: id,
                nickname,
                quit_message: None,
            });
            let _ = self.dispatch_event(&mut quit_event);
            if !is_local {
                if let super::api::ServerEvent::PlayerQuit(ev) = quit_event {
                    if let Some(msg) = ev.quit_message {
                        if !msg.trim().is_empty() {
                            self.emit(ServerOutgoing::Broadcast(ServerPacket::ChatMessage {
                                sender: "Server".to_string(),
                                text: msg,
                                is_system: true,
                            }));
                        }
                    }
                }
            }
        }
        self.api.on_player_disconnect(id);
        if let Some(host) = self.scripts.take() {
            let host = crate::features::scripting::ScriptHost::clear_player_waiters_and_temp(
                host, self, id,
            );
            self.scripts = Some(host);
        }
        self.flush_api_sync();
        super::inventory_use::clear_player_mining_progress(self, id);
        super::skins::release_player_skin(self, id);
        self.active_locate_jobs.remove(&Some(id));
        self.locate_cooldowns.remove(&id);
        self.tpa_requests
            .retain(|req| req.requester_id != id && req.target_id != id);
        let removed = self.players.remove(&id);
        if removed.as_ref().is_some_and(|p| p.dimension == DimensionId::Overworld.to_u8()) {
            super::sim_interact::evaluate_sleep_threshold(self, None);
        }
        removed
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

    pub fn handle_player_death(
        &mut self,
        id: u32,
        cause: DeathCause,
    ) -> bool {
        handle_player_death(self, id, cause)
    }
    pub fn handle_player_respawn(&mut self, id: u32) -> Option<(f32, f32, f32, u8)> {
        handle_player_respawn(self, id)
    }
    pub fn handle_attack_player(&mut self, attacker_id: u32, target_id: u32) -> bool {
        handle_attack_player(self, attacker_id, target_id)
    }
    pub fn apply_player_damage(
        &mut self,
        victim_id: u32,
        attacker_id: u32,
        amount: f32,
        knockback_x: f32,
        knockback_z: f32,
        cause: DeathCause,
        attacker_pos: Option<crate::core::math::Vec3>,
    ) -> bool {
        apply_player_damage(
            self,
            victim_id,
            attacker_id,
            amount,
            knockback_x,
            knockback_z,
            cause,
            attacker_pos,
        )
    }
    pub fn handle_attack_mob(
        &mut self,
        pid: u32,
        mob_id: u32,
        dmg: f32,
    ) -> Result<(), &'static str> {
        handle_attack_mob(self, pid, mob_id, dmg)
    }
    pub fn handle_spawn_mob(
        &mut self,
        pid: u32,
        kind: u8,
        x: f32,
        y: f32,
        z: f32,
        held: Option<u8>,
    ) -> Result<u32, &'static str> {
        handle_spawn_mob(self, pid, kind, x, y, z, held)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn handle_shoot_arrow(
        &mut self,
        pid: u32,
        dim: u8,
        x: f32,
        y: f32,
        z: f32,
        vx: f32,
        vy: f32,
        vz: f32,
        dmg: f32,
    ) -> Result<u32, &'static str> {
        handle_shoot_arrow(self, pid, dim, x, y, z, vx, vy, vz, dmg)
    }
    pub fn handle_pickup_arrow(&mut self, pid: u32, arrow_id: u32) -> bool {
        handle_pickup_arrow(self, pid, arrow_id)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn handle_drop_item(
        &mut self,
        pid: u32,
        dim: u8,
        x: f32,
        y: f32,
        z: f32,
        vx: f32,
        vy: f32,
        vz: f32,
        blk: u8,
        cnt: u8,
    ) -> Result<u32, &'static str> {
        handle_drop_item(self, pid, dim, x, y, z, vx, vy, vz, blk, cnt)
    }
    pub fn handle_pickup_item(&mut self, pid: u32, item_id: u32) -> bool {
        handle_pickup_item(self, pid, item_id)
    }
    pub fn handle_interact_block(
        &mut self,
        pid: u32,
        dim: u8,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<(), &'static str> {
        handle_interact_block(self, pid, dim, x, y, z)
    }

    pub fn weather_snapshot(&self) -> WeatherSnapshot {
        self.sim.weather_snapshot()
    }
    pub fn mob_snapshot_entries(&self) -> Vec<MobSyncEntry> {
        self.entities.mob_snapshot_entries()
    }
    pub fn item_sync_entries(&self) -> Vec<WorldItemEntry> {
        self.entities.item_sync_entries()
    }
    pub fn arrow_sync_entries(&self) -> Vec<ArrowEntry> {
        self.entities.arrow_sync_entries()
    }
    pub fn tnt_sync_entries(&self) -> Vec<PrimedTntEntry> {
        self.sim.tnt_sync_entries()
    }

    pub fn authoritative_gamemode(&self, id: u32) -> u8 {
        self.players
            .get(&id)
            .map_or(self.config.default_gamemode.min(3), |p| p.gamemode)
    }

    pub fn player_position_collides(
        &self,
        dimension: u8,
        position: crate::core::math::Vec3,
        is_sneaking: bool,
    ) -> bool {
        self.player_position_collides_in_world(u16::from(dimension), position, is_sneaking)
    }

    pub fn player_position_collides_in_world(
        &self,
        world_id: u16,
        position: crate::core::math::Vec3,
        _is_sneaking: bool,
    ) -> bool {
        let Some((storage, dim)) = self.world_storage(world_id) else {
            return false;
        };
        let half_width = crate::features::physics::PLAYER_HALF_WIDTH;
        let aabb_collides = |eye_offset: f32, height: f32| {
            let feet_y = position.y - eye_offset;
            let min = crate::core::math::Vec3::new(
                position.x - half_width,
                feet_y + 0.02,
                position.z - half_width,
            );
            let max = crate::core::math::Vec3::new(
                position.x + half_width,
                feet_y + height - 0.02,
                position.z + half_width,
            );
            box_collides_server_world(storage, dim, min, max)
        };
        let standing_collides = aabb_collides(
            crate::features::physics::STANDING_EYE_OFFSET,
            crate::features::physics::STANDING_HEIGHT,
        );
        if !standing_collides {
            return false;
        }
        aabb_collides(
            crate::features::physics::CROUCH_EYE_OFFSET,
            crate::features::physics::CROUCH_HEIGHT,
        )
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

    pub fn mark_player_dirty(&mut self, id: u32, flag: u32) {
        if let Some(p) = self.players.get_mut(&id) {
            p.dirty.mark(flag);
        }
    }

    pub fn mark_block_dirty(&mut self, dim: DimensionId, pos: IVec3, block: BlockId, meta: u8) {
        self.replication.mark_block(dim, pos, block, meta);
    }

    pub fn mark_container_dirty(&mut self, dim: DimensionId, pos: IVec3) {
        self.replication.mark_container(dim, pos);
    }

    pub fn flush_replication_now(&mut self) {
        flush_replication(self);
    }

    pub fn send_permissions(&mut self, player_id: u32) {
        self.mark_player_dirty(player_id, PlayerDirty::PERMISSIONS);
    }

    pub fn send_vitals(&mut self, player_id: u32) {
        self.mark_player_dirty(player_id, PlayerDirty::VITALS);
    }

    pub fn set_player_jump_boost(
        &mut self,
        player_id: u32,
        amplifier: Option<u8>,
        duration: f32,
    ) {
        if let Some(player) = self.players.get_mut(&player_id) {
            let timer = if duration == -1.0 {
                -1.0
            } else if duration.is_finite() && duration > 0.0 {
                duration
            } else {
                0.0
            };
            player.jump_boost_amplifier = if timer == 0.0 { None } else { amplifier };
            player.jump_boost_timer = timer;
        }
    }

    pub fn drain_outgoing(&mut self) -> Vec<ServerOutgoing> {
        flush_replication(self);
        std::mem::take(&mut self.outgoing)
    }

    pub fn execute_command(&mut self, sender_id: Option<u32>, raw_line: &str) {
        execute_command(self, sender_id, raw_line);
    }
}
