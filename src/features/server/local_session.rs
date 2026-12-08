//! Sesja lokalnego serwera in-process (`LocalServerSession`) łącząca Singleplayer z `ServerCore` bez TCP.
//! Przekazuje chunki zero-copy przez `Arc` (`LocalChunkArc`), obsługuje akcje gracza oraz synchronizuje stan pod zapis `RUSTCRAFT10`.

use std::collections::HashMap;
use std::sync::Arc;

use crate::core::math::Vec3;
use crate::features::entities::MobKind;
use crate::features::net::protocol::{
    ChestSnapshot, ClientPacket, FurnaceSnapshot, InventorySnapshot, PlayerData, ServerPacket,
};
use crate::features::player::QuestProgress;
use crate::features::world::{WeatherType, World};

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
        fluid_meta: Option<Arc<Vec<u8>>>,
    },
}

/// Wewnątrzprocesowa sesja Singleplayera oparta bezpośrednio o `ServerCore`.
pub struct LocalServerSession {
    pub core: ServerCore,
    pub local_player_id: u32,
    pub save_slot: u8,
    pub last_view_distance: u8,
    pub last_acknowledged_teleport_id: u32,
    tick_accum: f32,
    pickup_cooldowns: HashMap<(u8, u32), f64>,
    pending_events: Vec<LocalSessionEvent>,
}

impl LocalServerSession {
    pub fn from_world(
        save_slot: u8,
        loaded_world: World,
        start_pos: Vec3,
        nickname: String,
        view_distance: u8,
        initial_inv: InventorySnapshot,
    ) -> (Self, World) {
        let slot_dir = (save_slot > 0).then(|| crate::features::world::save_slot_dir(save_slot));
        Self::from_world_with_script_dir(
            save_slot,
            loaded_world,
            start_pos,
            nickname,
            view_distance,
            initial_inv,
            slot_dir.as_deref(),
        )
    }

    pub fn from_world_with_script_dir(
        save_slot: u8,
        mut loaded_world: World,
        start_pos: Vec3,
        nickname: String,
        view_distance: u8,
        initial_inv: InventorySnapshot,
        script_dir: Option<&std::path::Path>,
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
        let saved_entities = std::mem::take(&mut loaded_world.saved_entities);

        let seed = loaded_world.seed;
        let world_name = loaded_world.name.clone();
        let gamemode = loaded_world.gamemode;
        let generator_type = loaded_world.generator_type;
        let saved_player = loaded_world.saved_player.clone();
        let view_dist = view_distance.clamp(2, 128);

        let world_spawn = loaded_world.world_spawn.unwrap_or(start_pos);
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
            spawn_pos: (world_spawn.x, world_spawn.y, world_spawn.z),
            spawn_protection: 0,
            level_name: world_name.clone(),
            auto_save_interval_secs: 300,
            skeleton_arrows_pickup: true,
            arrow_despawn_seconds: 30.0,
            worldmap_full_visibility: true,
            worldmap_max_zoom_out: crate::features::ui::minimap::MAX_TILE_ZOOM_OUT,
            ..ServerCoreConfig::default()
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

        core.entities.restore_saved_entities(&saved_entities);

        core.world.hydrate_from_loaded_world(loaded_world);
        core.world
            .pregenerate_spawn((start_pos.x, start_pos.y, start_pos.z), 2);

        if let Some(dir) = script_dir.filter(|d| d.is_dir()) {
            if let Some(host) = core.scripts.take() {
                let (host, errs) = crate::features::scripting::ScriptHost::load_from_save_slot_dir(
                    host,
                    &mut core,
                    dir,
                );
                let loaded = host.plugins.len();
                core.scripts = Some(host);
                if loaded > 0 {
                    crate::log_info!(
                        "SCRIPT",
                        "Loaded {} singleplayer script package(s) from {}",
                        loaded,
                        dir.display()
                    );
                }
                for err in errs {
                    crate::log_warn!("SCRIPT", "Singleplayer script error: {}", err);
                }
            }
        }

        let local_id = 1u32;
        let join_data = PlayerData {
            x: start_pos.x,
            y: start_pos.y,
            z: start_pos.z,
            health: saved_player.as_ref().map_or(20.0, |d| d.health),
            max_health: saved_player.as_ref().map_or(20.0, |d| d.max_health),
            hunger: saved_player.as_ref().map_or(20.0, |d| d.hunger),
            max_hunger: saved_player.as_ref().map_or(20.0, |d| d.max_hunger),
            saturation: saved_player.as_ref().map_or(5.0, |d| d.saturation),
            exhaustion: saved_player.as_ref().map_or(0.0, |d| d.exhaustion),
            air: saved_player.as_ref().map_or(20.0, |d| d.air),
            selected_hotbar_slot: initial_inv.selected_hotbar_slot.min(9),
            hotbar: initial_inv.hotbar,
            main: initial_inv.main,
            armor: initial_inv.armor,
            offhand: initial_inv.offhand,
            spawn_point: saved_player
                .as_ref()
                .and_then(|d| d.spawn_point.map(|p| (p.x, p.y, p.z))),
            dimension: active_dim.to_u8(),
            gamemode: gamemode as u8,
        };
        core.on_player_join(local_id, nickname, Some(join_data), true, true, true, &[]);
        if let (Some(sp), Some(p)) = (saved_player.as_ref(), core.players.get_mut(&local_id)) {
            p.cursor_item = sp.held_item;
            p.fire_timer = sp.fire_timer.max(0.0);
            p.jump_boost_amplifier = sp.jump_boost_amplifier;
            p.jump_boost_timer = sp.jump_boost_timer.max(0.0);
        }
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

        let pending_events = drain_core_to_local(&mut core, local_id);

        let session = Self {
            core,
            local_player_id: local_id,
            save_slot,
            last_view_distance: view_dist,
            last_acknowledged_teleport_id: 0,
            tick_accum: 0.0,
            pickup_cooldowns: HashMap::new(),
            pending_events,
        };
        (session, thin_world)
    }

    pub fn tick(&mut self, dt: f32) -> Vec<LocalSessionEvent> {
        let clamped_dt = if dt.is_finite() { dt.clamp(0.0, 0.25) } else { 0.0 };
        self.tick_accum += clamped_dt;
        while self.tick_accum + 1e-6 >= 0.05 {
            self.core.tick(0.05);
            self.tick_accum = (self.tick_accum - 0.05).max(0.0);
        }
        let mut events = std::mem::take(&mut self.pending_events);
        events.extend(drain_core_to_local(&mut self.core, self.local_player_id));
        for ev in &events {
            if let LocalSessionEvent::Packet(ServerPacket::Teleport { teleport_id, .. }) = ev {
                self.last_acknowledged_teleport_id = *teleport_id;
            }
        }
        events
    }

    pub fn drain_pending(&mut self) -> Vec<LocalSessionEvent> {
        let mut events = std::mem::take(&mut self.pending_events);
        events.extend(drain_core_to_local(&mut self.core, self.local_player_id));
        for ev in &events {
            if let LocalSessionEvent::Packet(ServerPacket::Teleport { teleport_id, .. }) = ev {
                self.last_acknowledged_teleport_id = *teleport_id;
            }
        }
        events
    }

    fn dispatch_local_packet(&mut self, packet: ClientPacket) {
        let _ = self
            .core
            .handle_client_packet(self.local_player_id, packet, None, true);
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
        self.dispatch_local_packet(ClientPacket::PlayerMove {
            x: pos.x,
            y: pos.y,
            z: pos.z,
            yaw,
            pitch,
            is_sneaking,
            is_sprinting,
            is_blocking,
            dimension,
            last_teleport_id: self.last_acknowledged_teleport_id,
        });
    }

    pub fn send_view_distance(&mut self, chunks: u8) {
        let clamped = chunks.clamp(2, 128);
        // DLACZEGO: W trybie lokalnym gracz kontroluje limit serwera — zwiększenie Render Distance
        // w trakcie gry musi zaktualizować `core.config.view_distance`, inaczej `set_player_view_distance`
        // obetnie zasięg do początkowej wartości z momentu uruchomienia świata.
        self.core.config.view_distance = clamped;
        self.last_view_distance = clamped;
        self.dispatch_local_packet(ClientPacket::ViewDistance { chunks: clamped });
    }

    pub fn send_block_change(&mut self, x: i32, y: i32, z: i32, block: u8, dimension: u8) {
        self.dispatch_local_packet(ClientPacket::BlockChange {
            x,
            y,
            z,
            block,
            dimension,
        });
    }

    pub fn send_chat(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        self.dispatch_local_packet(ClientPacket::ChatMessage {
            text: trimmed.to_string(),
        });
    }

    pub fn send_attack_mob(&mut self, mob_id: u32, damage: f32) {
        self.dispatch_local_packet(ClientPacket::AttackMob { mob_id, damage });
    }

    pub fn send_spawn_mob(&mut self, kind: MobKind, pos: Vec3) {
        self.dispatch_local_packet(ClientPacket::SpawnMob {
            kind: kind as u8,
            x: pos.x,
            y: pos.y,
            z: pos.z,
        });
    }

    pub fn send_shoot_arrow(&mut self, dim: u8, pos: Vec3, vel: Vec3, damage: f32) {
        self.dispatch_local_packet(ClientPacket::ShootArrow {
            dimension: dim,
            x: pos.x,
            y: pos.y,
            z: pos.z,
            vx: vel.x,
            vy: vel.y,
            vz: vel.z,
            damage,
        });
    }

    pub fn send_pickup_arrow(&mut self, arrow_id: u32) {
        if self.allow_pickup(1, arrow_id) {
            self.dispatch_local_packet(ClientPacket::PickupArrow { arrow_id });
        }
    }

    pub fn send_drop_item(&mut self, dim: u8, pos: Vec3, vel: Vec3, block: u8, count: u8) {
        self.dispatch_local_packet(ClientPacket::DropItem {
            dimension: dim,
            x: pos.x,
            y: pos.y,
            z: pos.z,
            vx: vel.x,
            vy: vel.y,
            vz: vel.z,
            block,
            count,
        });
    }

    pub fn send_pickup_item(&mut self, item_id: u32) {
        if self.allow_pickup(0, item_id) {
            self.dispatch_local_packet(ClientPacket::PickupItem { item_id });
        }
    }

    pub fn send_interact_block(&mut self, dimension: u8, x: i32, y: i32, z: i32) {
        self.dispatch_local_packet(ClientPacket::InteractBlock {
            dimension,
            x,
            y,
            z,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn send_container_action(
        &mut self,
        base_rev: u32,
        inv_rev: u32,
        dimension: u8,
        kind: u8,
        x: i32,
        y: i32,
        z: i32,
        inv: InventorySnapshot,
        chest: Option<ChestSnapshot>,
        furnace: Option<FurnaceSnapshot>,
    ) {
        self.dispatch_local_packet(ClientPacket::ContainerAction {
            base_rev,
            inv_rev,
            dimension,
            kind,
            x,
            y,
            z,
            inv,
            chest,
            furnace,
        });
    }

    pub fn send_select_hotbar_slot(&mut self, slot: u8) {
        self.dispatch_local_packet(ClientPacket::SelectHotbarSlot { slot });
    }

    pub fn send_inventory_rearrange(&mut self, base_rev: u32, inv: InventorySnapshot) {
        self.dispatch_local_packet(ClientPacket::InventoryRearrange { base_rev, inv });
    }

    pub fn apply_inventory_layout(&mut self, data: &PlayerData) {
        let _ = self.core.apply_client_inventory_layout(self.local_player_id, data);
    }

    pub fn send_start_mining(&mut self, dimension: u8, x: i32, y: i32, z: i32) {
        self.dispatch_local_packet(ClientPacket::StartMining {
            dimension,
            x,
            y,
            z,
        });
    }

    pub fn send_stop_mining(&mut self) {
        self.dispatch_local_packet(ClientPacket::StopMining);
    }

    pub fn send_craft_recipe(&mut self, grid_size: u8, pattern: &[u8], times: u8, to_cursor: bool) {
        self.dispatch_local_packet(ClientPacket::CraftRecipe {
            grid_size,
            pattern: pattern.to_vec(),
            times,
            to_cursor,
        });
    }

    pub fn send_interact_mob(&mut self, mob_id: u32) {
        self.dispatch_local_packet(ClientPacket::InteractMob { mob_id });
    }

    pub fn send_villager_trade(&mut self, mob_id: u32, trade_idx: u8) {
        self.dispatch_local_packet(ClientPacket::VillagerTrade { mob_id, trade_idx });
    }

    pub fn send_fishing_action(&mut self, action: u8, dimension: u8, x: f32, y: f32, z: f32) {
        self.dispatch_local_packet(ClientPacket::FishingAction {
            action,
            dimension,
            x,
            y,
            z,
        });
    }

    pub fn send_consume_held_item(&mut self) {
        self.dispatch_local_packet(ClientPacket::ConsumeHeldItem);
    }

    pub fn send_eating_state(&mut self, food_block: u8) {
        self.dispatch_local_packet(ClientPacket::EatingState { food_block });
    }

    pub fn send_claim_quest_reward(&mut self, quest_idx: u8) {
        self.dispatch_local_packet(ClientPacket::ClaimQuestReward { quest_idx });
    }

    pub fn set_quest_progress(&mut self, progress: QuestProgress) {
        if let Some(player) = self.core.players.get_mut(&self.local_player_id) {
            player.quest_progress = progress;
        }
    }

    pub fn set_achievement_progress(
        &mut self,
        progress: crate::features::player::AchievementProgress,
    ) {
        if let Some(player) = self.core.players.get_mut(&self.local_player_id) {
            player.achievement_progress = progress;
        }
    }

    pub fn send_worldmap_tile_request(&mut self, dimension: u8, zoom: u8, tiles: Vec<(i32, i32)>) {
        self.dispatch_local_packet(ClientPacket::WorldMapTileRequest {
            dimension,
            zoom,
            tiles,
        });
    }

    pub fn send_portal_ignite(&mut self, dimension: u8, x: i32, y: i32, z: i32) {
        self.dispatch_local_packet(ClientPacket::PortalIgniteRequest {
            dimension,
            x,
            y,
            z,
        });
    }

    pub fn send_player_death(&mut self, cause: crate::features::player::DeathCause) {
        self.dispatch_local_packet(ClientPacket::PlayerDeath { cause });
    }

    pub fn send_player_respawn(&mut self) {
        self.dispatch_local_packet(ClientPacket::PlayerRespawn);
    }

    pub fn send_script_modal_action(
        &mut self,
        modal_id: String,
        action_kind: u8,
        index: u16,
        button: u8,
    ) {
        self.dispatch_local_packet(ClientPacket::ScriptModalAction {
            modal_id,
            action_kind,
            index,
            button,
        });
    }

    pub fn send_use_held_item(&mut self, dimension: u8, target_block: Option<(i32, i32, i32)>) {
        self.dispatch_local_packet(ClientPacket::UseHeldItem {
            dimension,
            target_block,
        });
    }

    fn allow_pickup(&mut self, kind: u8, id: u32) -> bool {
        let now = self.core.sim_time;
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
                fluid_meta,
            } if player_id == local_id => {
                out.push(LocalSessionEvent::ChunkArc {
                    dimension,
                    cx,
                    cz,
                    blocks,
                    biomes,
                    fluid_meta,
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
