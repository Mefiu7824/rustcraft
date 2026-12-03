//! Autorytatywny stan śmierci i respawnu graczy w `ServerCore`.
//! Waliduje śmierć, blokuje duplikaty, rozwiązuje punkt respawnu (łóżko vs spawn świata) i emituje `PlayerState`/`Teleport`.

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{PlayerPosUpdate, ServerPacket};
use crate::features::physics::STANDING_EYE_OFFSET;
use crate::features::player::ItemStack;
use crate::features::world::DimensionId;

use super::core::{ServerCore, ServerOutgoing};

impl ServerCore {
    pub fn set_player_held_item(&mut self, id: u32, block: Option<u8>) {
        if let Some(p) = self.players.get_mut(&id) {
            let slot = (p.selected_hotbar_slot as usize).min(9);
            p.inventory.hotbar[slot] = block
                .map(BlockId::from_u8)
                .filter(|&b| b != BlockId::Air)
                .map(|b| ItemStack::new(b, 1));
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
}

pub(super) fn handle_player_death(
    core: &mut ServerCore,
    player_id: u32,
    cause: crate::features::player::DeathCause,
) -> bool {
    let (dim, nickname) = {
        let Some(p) = core.players.get_mut(&player_id) else {
            return false;
        };
        if p.is_dead {
            return false;
        }
        p.is_dead = true;
        (p.dimension, p.nickname.clone())
    };

    core.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerState {
        player_id,
        is_dead: true,
        dimension: dim,
    }));
    core.emit(ServerOutgoing::Broadcast(ServerPacket::ChatMessage {
        sender: "Server".to_string(),
        text: cause.death_message(&nickname),
        is_system: true,
    }));
    true
}

pub(super) fn handle_player_respawn(
    core: &mut ServerCore,
    player_id: u32,
) -> Option<(f32, f32, f32, u8)> {
    let (is_dead, spawn_point, yaw) = {
        let p = core.players.get(&player_id)?;
        (p.is_dead, p.spawn_point, p.yaw)
    };
    if !is_dead {
        return None;
    }

    let mut clear_spawn_point = false;
    let (rx, ry, rz) = if let Some((bx, by, bz)) = spawn_point {
        core.world
            .ensure_chunk_sync(DimensionId::Overworld, bx >> 4, bz >> 4);
        if core
            .world
            .get_block(DimensionId::Overworld, IVec3::new(bx, by, bz))
            == BlockId::Bed
        {
            (
                bx as f32 + 0.5,
                by as f32 + 1.0 + STANDING_EYE_OFFSET,
                bz as f32 + 0.5,
            )
        } else {
            clear_spawn_point = true;
            core.config.spawn_pos
        }
    } else {
        core.config.spawn_pos
    };

    if let Some(p) = core.players.get_mut(&player_id) {
        p.is_dead = false;
        p.dimension = 0;
        p.x = rx;
        p.y = ry;
        p.z = rz;
        p.pitch = 0.0;
        p.is_sneaking = false;
        p.is_sprinting = false;
        if clear_spawn_point {
            p.spawn_point = None;
        }
    }

    core.emit(ServerOutgoing::ToPlayer(
        player_id,
        ServerPacket::Teleport {
            x: rx,
            y: ry,
            z: rz,
            dimension: 0,
        },
    ));
    core.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerState {
        player_id,
        is_dead: false,
        dimension: 0,
    }));
    core.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerPositions {
        updates: vec![PlayerPosUpdate {
            id: player_id,
            x: rx,
            y: ry,
            z: rz,
            yaw,
            pitch: 0.0,
            is_sneaking: false,
            is_sprinting: false,
            dimension: 0,
            is_dead: false,
        }],
    }));

    Some((rx, ry, rz, 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::server::{OpsStore, PermissionLevel, ServerCoreConfig, WorldPersistence};

    fn test_core() -> ServerCore {
        let cfg = ServerCoreConfig {
            level_seed: 133742,
            motd: String::new(),
            max_players: 8,
            pvp: true,
            default_gamemode: 0,
            force_gamemode: false,
            op_permission_level: PermissionLevel::Owner,
            allow_spawn_command: false,
            difficulty: "normal".to_string(),
            view_distance: 4,
            spawn_pos: (8.5, 50.0, 8.5),
            level_name: "test".to_string(),
            auto_save_interval_secs: 60,
            skeleton_arrows_pickup: true,
            arrow_despawn_seconds: 30.0,
        };
        ServerCore::new(
            cfg,
            OpsStore::memory(PermissionLevel::Owner),
            WorldPersistence::Memory,
        )
    }

    #[test]
    fn death_is_idempotent_blocks_actions_and_respawn_respects_bed_or_spawn() {
        let mut core = test_core();
        core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
        core.world
            .set_block(DimensionId::Overworld, IVec3::new(12, 42, 12), BlockId::Bed);
        core.add_player(1, "Alice".to_string(), Some(0), false, (12.5, 43.0, 12.5), 1);
        core.set_player_spawn_point(1, Some((12, 42, 12)));

        // Alive player cannot trigger respawn.
        assert!(core.handle_player_respawn(1).is_none());

        // Death transitions once and ignores duplicates.
        assert!(core.handle_player_death(
            1,
            crate::features::player::DeathCause::Fall,
        ));
        assert!(!core.handle_player_death(
            1,
            crate::features::player::DeathCause::Unknown,
        ));
        assert!(core.is_player_dead(1));
        let out = core.drain_outgoing();
        assert_eq!(out.len(), 2);
        assert!(matches!(
            &out[0],
            ServerOutgoing::Broadcast(ServerPacket::PlayerState {
                player_id: 1,
                is_dead: true,
                dimension: 1
            })
        ));
        assert!(matches!(
            &out[1],
            ServerOutgoing::Broadcast(ServerPacket::ChatMessage { text, .. })
                if text == "Alice died from fall damage"
        ));

        // Dead player cannot modify blocks or ignite portals.
        assert!(core
            .handle_block_change(1, 1, 12, 40, 12, BlockId::Dirt.to_u8())
            .is_err());
        assert!(core.handle_portal_ignite_request(1, 1, 12, 40, 12).is_err());

        // Respawn restores Overworld at intact Bed.
        let respawn = core.handle_player_respawn(1).unwrap();
        assert_eq!(respawn, (12.5, 43.0 + STANDING_EYE_OFFSET, 12.5, 0));
        assert!(!core.is_player_dead(1));
        let out2 = core.drain_outgoing();
        assert!(out2.iter().any(|o| matches!(
            o,
            ServerOutgoing::ToPlayer(1, ServerPacket::Teleport { dimension: 0, .. })
        )));
        assert!(out2.iter().any(|o| matches!(
            o,
            ServerOutgoing::Broadcast(ServerPacket::PlayerState {
                player_id: 1,
                is_dead: false,
                dimension: 0
            })
        )));

        // Breaking the bed causes next respawn to fall back to config.spawn_pos.
        core.world
            .set_block(DimensionId::Overworld, IVec3::new(12, 42, 12), BlockId::Air);
        assert!(core.handle_player_death(
            1,
            crate::features::player::DeathCause::Unknown,
        ));
        let respawn2 = core.handle_player_respawn(1).unwrap();
        assert_eq!(respawn2, (8.5, 50.0, 8.5, 0));
        assert_eq!(core.players.get(&1).unwrap().spawn_point, None);
    }
}
