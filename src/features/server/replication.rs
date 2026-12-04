//! Centralny mechanizm replikacji stanu serwera (`ReplicationHub`, `Replicated<T>`, `PlayerDirty`, `WorldDirty`).
//! Zbiera flagi brudnych pól podczas ticka i wysyła deduplikowane pakiety w jednym przebiegu `flush_replication`.

use std::collections::{HashMap, HashSet};

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;
use crate::features::world::{ChestData, DimensionId, FurnaceData};

use super::core::{ServerCore, ServerOutgoing};
use super::inventory_auth::snapshot_from_server_player;
use super::sim_interact::{chest_to_snapshot, furnace_to_snapshot};

/// Generic revision-tracked wrapper for authoritative server state.
#[derive(Clone, Debug)]
pub struct Replicated<T> {
    value: T,
    rev: u32,
}

impl<T> Replicated<T> {
    pub fn new(value: T) -> Self {
        Self { value, rev: 1 }
    }

    #[inline]
    pub fn get(&self) -> &T {
        &self.value
    }

    #[inline]
    pub fn get_mut(&mut self) -> &mut T {
        self.rev = self.rev.wrapping_add(1).max(1);
        &mut self.value
    }

    #[inline]
    pub fn set_if_changed(&mut self, next: T) -> bool
    where
        T: PartialEq,
    {
        if self.value != next {
            self.value = next;
            self.rev = self.rev.wrapping_add(1).max(1);
            true
        } else {
            false
        }
    }

    #[inline]
    pub fn rev(&self) -> u32 {
        self.rev
    }
}

/// Per-player dirty flags flushed once at the end of `ServerCore::tick`.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerDirty(pub u32);

impl PlayerDirty {
    pub const INVENTORY: u32 = 1 << 0;
    pub const VITALS: u32 = 1 << 1;
    pub const PERMISSIONS: u32 = 1 << 2;
    pub const INITIAL_SYNC: u32 = 1 << 3;
    pub const ACHIEVEMENTS: u32 = 1 << 4;

    #[inline]
    pub fn mark(&mut self, flag: u32) {
        self.0 |= flag;
    }

    #[inline]
    pub fn take(&mut self, flag: u32) -> bool {
        let had = (self.0 & flag) != 0;
        self.0 &= !flag;
        had
    }
}

/// World-wide dirty flags flushed with optional cadence throttling.
#[derive(Clone, Copy, Debug, Default)]
pub struct WorldDirty(pub u32);

impl WorldDirty {
    pub const TIME: u32 = 1 << 0;
    pub const WEATHER: u32 = 1 << 1;
    pub const MOBS: u32 = 1 << 2;
    pub const ITEMS: u32 = 1 << 3;
    pub const ARROWS: u32 = 1 << 4;
    pub const TNTS: u32 = 1 << 5;

    #[inline]
    pub fn mark(&mut self, flag: u32) {
        self.0 |= flag;
    }

    #[inline]
    pub fn take(&mut self, flag: u32) -> bool {
        let had = (self.0 & flag) != 0;
        self.0 &= !flag;
        had
    }
}

/// Central per-tick replication coalescer owned by `ServerCore`.
#[derive(Default)]
pub struct ReplicationHub {
    pub dirty_blocks: HashMap<(DimensionId, IVec3), (BlockId, u8)>,
    pub dirty_containers: HashSet<(DimensionId, IVec3)>,
    pub world_dirty: WorldDirty,
}

impl ReplicationHub {
    #[inline]
    pub fn mark_block(&mut self, dim: DimensionId, pos: IVec3, block: BlockId, meta: u8) {
        self.dirty_blocks.insert((dim, pos), (block, meta));
    }

    #[inline]
    pub fn mark_container(&mut self, dim: DimensionId, pos: IVec3) {
        self.dirty_containers.insert((dim, pos));
    }

    #[inline]
    pub fn mark_world(&mut self, flag: u32) {
        self.world_dirty.mark(flag);
    }
}

pub(super) fn flush_replication(core: &mut ServerCore) {
    flush_player_dirty(core);
    flush_dirty_blocks(core);
    flush_dirty_containers(core);
    flush_world_dirty(core);
}

fn flush_player_dirty(core: &mut ServerCore) {
    let player_ids: Vec<u32> = core.players.keys().copied().collect();
    for id in player_ids {
        let (emit_perms, emit_vitals, emit_inv, emit_ach) = {
            let Some(p) = core.players.get_mut(&id) else {
                continue;
            };
            let _ = p.dirty.take(PlayerDirty::INITIAL_SYNC);
            let perms = p.dirty.take(PlayerDirty::PERMISSIONS);
            let vitals = p.dirty.take(PlayerDirty::VITALS);
            if vitals {
                p.vitals_rev = p.vitals_rev.wrapping_add(1).max(1);
            }
            let inv = p.dirty.take(PlayerDirty::INVENTORY);
            if inv {
                p.inv_rev = p.inv_rev.wrapping_add(1).max(1);
            }
            let ach = p.dirty.take(PlayerDirty::ACHIEVEMENTS);
            (perms, vitals, inv, ach)
        };

        let Some(p) = core.players.get(&id) else {
            continue;
        };
        let perms_pkt = emit_perms.then(|| ServerPacket::PlayerPermissions {
            gamemode: p.gamemode,
            permission_level: p.permission_level.to_u8(),
            allow_fly: p.allow_fly,
        });
        let vitals_pkt = emit_vitals.then(|| ServerPacket::PlayerVitalsSync {
            health: p.health,
            max_health: p.max_health,
            hunger: p.hunger,
            max_hunger: p.max_hunger,
            saturation: p.saturation,
            exhaustion: p.exhaustion,
            air: p.air,
            max_air: p.max_air,
            death_cause: p.death_cause as u8,
            fire_timer: p.fire_timer.max(0.0),
        });
        let inv_pkt = emit_inv.then(|| ServerPacket::InventorySync {
            rev: p.inv_rev,
            inv: snapshot_from_server_player(p),
        });
        let ach_pkt = emit_ach.then(|| ServerPacket::AchievementProgressSync {
            data: p.achievement_progress.encode().to_vec(),
        });
        for pkt in [perms_pkt, vitals_pkt, inv_pkt, ach_pkt].into_iter().flatten() {
            core.emit(ServerOutgoing::ToPlayer(id, pkt));
        }
    }
}

fn flush_dirty_blocks(core: &mut ServerCore) {
    if core.replication.dirty_blocks.is_empty() {
        return;
    }
    let dirty = std::mem::take(&mut core.replication.dirty_blocks);
    for ((dim, pos), (block, meta)) in dirty {
        let chunk_key = (dim, pos.x >> 4, pos.z >> 4);
        let targets: Vec<u32> = core
            .players
            .values()
            .filter(|pl| pl.loaded_chunks.contains(&chunk_key))
            .map(|pl| pl.id)
            .collect();
        if targets.is_empty() {
            continue;
        }
        let pkt = ServerPacket::BlockChange {
            x: pos.x,
            y: pos.y,
            z: pos.z,
            block: block.to_u8(),
            meta,
            dimension: dim.to_u8(),
        };
        for pid in targets {
            core.emit(ServerOutgoing::ToPlayer(pid, pkt.clone()));
        }
    }
}

fn flush_dirty_containers(core: &mut ServerCore) {
    if core.replication.dirty_containers.is_empty() {
        return;
    }
    let dirty = std::mem::take(&mut core.replication.dirty_containers);
    for (dim, pos) in dirty {
        let chunk_key = (dim, pos.x >> 4, pos.z >> 4);
        let targets: Vec<u32> = core
            .players
            .values()
            .filter(|pl| pl.loaded_chunks.contains(&chunk_key))
            .map(|pl| pl.id)
            .collect();
        if targets.is_empty() {
            continue;
        }
        let block = core.world.get_block(dim, pos);
        let (kind, chest, furnace) = if block == BlockId::Chest {
            let cur = core
                .sim
                .chests
                .get(&(dim, pos))
                .cloned()
                .unwrap_or_else(ChestData::new);
            (1, Some(chest_to_snapshot(pos, &cur)), None)
        } else if matches!(block, BlockId::Furnace | BlockId::FurnaceLit) {
            let cur = core
                .sim
                .furnaces
                .get(&(dim, pos))
                .cloned()
                .unwrap_or_else(FurnaceData::new);
            (2, None, Some(furnace_to_snapshot(pos, &cur)))
        } else {
            continue;
        };
        let rev = core.sim.container_rev(dim, pos);
        let pkt = ServerPacket::ContainerSync {
            rev,
            dimension: dim.to_u8(),
            kind,
            x: pos.x,
            y: pos.y,
            z: pos.z,
            chest,
            furnace,
        };
        for pid in targets {
            core.emit(ServerOutgoing::ToPlayer(pid, pkt.clone()));
        }
    }
}

fn flush_world_dirty(core: &mut ServerCore) {
    let time_dirty = core.replication.world_dirty.take(WorldDirty::TIME);
    let weather_dirty = core.replication.world_dirty.take(WorldDirty::WEATHER);
    if core.players.is_empty() {
        return;
    }
    if time_dirty {
        core.emit(ServerOutgoing::Broadcast(ServerPacket::TimeSync {
            time_of_day: core.time_of_day,
        }));
    }
    if weather_dirty {
        let weather = core.sim.weather_snapshot();
        core.emit(ServerOutgoing::Broadcast(ServerPacket::WeatherSync {
            weather,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::server::{OpsStore, PermissionLevel, ServerCoreConfig, WorldPersistence};

    fn test_core() -> ServerCore {
        ServerCore::new(
            ServerCoreConfig {
                level_seed: 133742, motd: String::new(), max_players: 8, pvp: true,
                default_gamemode: 0, force_gamemode: false,
                op_permission_level: PermissionLevel::Owner, allow_spawn_command: false,
                difficulty: "normal".to_string(), view_distance: 4,
                spawn_pos: (8.5, 50.0, 8.5), level_name: "test".to_string(),
                auto_save_interval_secs: 60, skeleton_arrows_pickup: true,
                arrow_despawn_seconds: 30.0,
                ..ServerCoreConfig::default()
            },
            OpsStore::memory(PermissionLevel::Owner),
            WorldPersistence::Memory,
        )
    }

    #[test]
    fn coalesces_multiple_inventory_marks_into_one_packet_per_tick() {
        let mut core = test_core();
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 50.0, 8.5), 0);
        core.drain_outgoing();
        for _ in 0..5 {
            core.mark_player_dirty(1, PlayerDirty::INVENTORY);
        }
        let inv_count = core
            .drain_outgoing()
            .into_iter()
            .filter(|e| matches!(e, ServerOutgoing::ToPlayer(1, ServerPacket::InventorySync { .. })))
            .count();
        assert_eq!(inv_count, 1);
        assert_eq!(core.players[&1].inv_rev, 1);
    }

    #[test]
    fn block_and_container_dirty_only_sent_to_players_with_loaded_chunk() {
        let mut core = test_core();
        core.add_player(1, "Near".to_string(), Some(0), false, (8.5, 50.0, 8.5), 0);
        core.add_player(2, "Far".to_string(), Some(0), false, (500.5, 50.0, 500.5), 0);
        core.players.get_mut(&1).unwrap().loaded_chunks.insert((DimensionId::Overworld, 0, 0));
        core.players.get_mut(&2).unwrap().loaded_chunks.insert((DimensionId::Overworld, 31, 31));
        core.drain_outgoing();

        let pos = IVec3::new(4, 50, 4);
        core.sim.chests.insert((DimensionId::Overworld, pos), ChestData::new());
        core.mark_block_dirty(DimensionId::Overworld, pos, BlockId::Chest, 0);
        core.mark_container_dirty(DimensionId::Overworld, pos);

        let out = core.drain_outgoing();
        assert!(out.iter().any(|e| matches!(e, ServerOutgoing::ToPlayer(1, ServerPacket::BlockChange { x: 4, y: 50, z: 4, .. }))));
        assert!(out.iter().any(|e| matches!(e, ServerOutgoing::ToPlayer(1, ServerPacket::ContainerSync { x: 4, y: 50, z: 4, .. }))));
        assert!(!out.iter().any(|e| matches!(e, ServerOutgoing::ToPlayer(2, _) | ServerOutgoing::Broadcast(ServerPacket::ContainerSync { .. }))));
    }

    #[test]
    fn replicated_wrapper_increments_rev_only_on_change() {
        let mut state = Replicated::new(10u32);
        assert_eq!(state.rev(), 1);
        assert!(!state.set_if_changed(10));
        assert_eq!(state.rev(), 1);
        assert!(state.set_if_changed(25));
        assert_eq!(*state.get(), 25);
        assert_eq!(state.rev(), 2);
        *state.get_mut() = 30;
        assert_eq!(state.rev(), 3);
    }
}
