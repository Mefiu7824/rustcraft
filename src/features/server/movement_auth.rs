//! Autorytatywna walidacja ruchu graczy, przejść przez portale i korekcja anty-cheat po stronie `ServerCore`.
//! Operuje wyłącznie na stanie `ServerPlayer` i czasie symulacji `core.sim_time` (bez `Instant` ani kodu TCP).

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{PlayerPosUpdate, ServerPacket};
use crate::features::physics::STANDING_EYE_OFFSET;
use crate::features::world::DimensionId;

use super::core::{ServerCore, ServerOutgoing, ServerPlayer};

#[allow(clippy::too_many_arguments)]
pub(super) fn validate_player_move(
    core: &mut ServerCore,
    player_id: u32,
    x: f32,
    y: f32,
    z: f32,
    yaw: f32,
    pitch: f32,
    is_sneaking: bool,
    is_sprinting: bool,
    is_blocking: bool,
    dimension: u8,
) {
    let Some(player) = core.players.get(&player_id).cloned() else {
        return;
    };
    if player.is_dead {
        return;
    }

    let current_dim = DimensionId::from_u8(player.dimension);
    let target_pos = Vec3::new(x, y, z);
    if dimension > 1 {
        correct_movement(core, &player, None);
        return;
    }
    let target_dim = DimensionId::from_u8(dimension);
    let old_pos = Vec3::new(player.x, player.y, player.z);
    let mut source_end = target_pos;
    let portal_transition = if target_dim != current_dim {
        let Some(translation) =
            find_portal_translation(core, current_dim, target_dim, old_pos, target_pos)
        else {
            correct_movement(core, &player, None);
            return;
        };
        source_end = target_pos - translation;
        true
    } else {
        false
    };

    let displacement = source_end - old_pos;
    let horizontal_distance =
        (displacement.x * displacement.x + displacement.z * displacement.z).sqrt();
    let vertical_distance = displacement.y.abs();
    let elapsed = ((core.sim_time - player.last_move_sim_time).max(0.0) as f32).min(1.0);
    let can_fly = player.allow_fly || player.gamemode == 1;
    let horizontal_speed = if can_fly {
        18.0
    } else if is_sprinting {
        8.0
    } else {
        5.5
    };
    let vertical_speed = if can_fly {
        18.0
    } else {
        8.0 + player
            .jump_boost_amplifier
            .map_or(0.0, |amplifier| (amplifier.min(25) as f32 + 1.0) * 1.5)
    };
    let horizontal_budget =
        (player.horizontal_move_budget + horizontal_speed * elapsed).min(1.0);
    let vertical_budget = (player.vertical_move_budget + vertical_speed * elapsed).min(1.0);
    if horizontal_distance > horizontal_budget || vertical_distance > vertical_budget {
        correct_movement(core, &player, None);
        return;
    }
    if core.player_position_collides(dimension, target_pos) {
        correct_movement(core, &player, None);
        return;
    }

    let feet = target_pos.y - STANDING_EYE_OFFSET;
    let below = core.world.get_block(
        target_dim,
        Vec3::new(target_pos.x, feet - 0.06, target_pos.z).floor_to_ivec(),
    );
    let feet_block = core.world.get_block(
        target_dim,
        Vec3::new(target_pos.x, feet, target_pos.z).floor_to_ivec(),
    );
    let eye_block = core.world.get_block(target_dim, target_pos.floor_to_ivec());
    let supported = below.is_solid();
    let in_safe_medium = matches!(feet_block, BlockId::Water | BlockId::Lava | BlockId::Ladder)
        || matches!(eye_block, BlockId::Water | BlockId::Lava | BlockId::Ladder);

    let mut next_last_safe_pos = player.last_safe_pos;
    let mut next_airborne_since = player.airborne_since_sim_time;
    let mut next_airborne_start_y = player.airborne_start_y;
    if !can_fly {
        if supported {
            next_last_safe_pos = (x, y, z);
            next_airborne_since = None;
            next_airborne_start_y = y;
        } else if in_safe_medium {
            next_airborne_since = None;
        } else {
            let now = core.sim_time;
            if next_airborne_since.is_none() {
                next_airborne_since = Some(now);
                next_airborne_start_y = y;
            } else if next_airborne_since.is_some_and(|start| now - start >= 1.5) {
                if y >= next_airborne_start_y - 0.5 {
                    let safe = Vec3::new(
                        next_last_safe_pos.0,
                        next_last_safe_pos.1,
                        next_last_safe_pos.2,
                    );
                    correct_movement(core, &player, Some(safe));
                    return;
                }
                next_airborne_since = Some(now);
                next_airborne_start_y = y;
            }
        }
    } else {
        next_airborne_since = None;
    }

    let sim_time = core.sim_time;
    core.update_player_pos(
        player_id,
        x,
        y,
        z,
        yaw,
        pitch,
        is_sneaking,
        is_sprinting,
        is_blocking,
        dimension,
    );
    if let Some(p) = core.players.get_mut(&player_id) {
        p.horizontal_move_budget = (horizontal_budget - horizontal_distance).max(0.0);
        p.vertical_move_budget = (vertical_budget - vertical_distance).max(0.0);
        p.last_move_sim_time = sim_time;
        p.last_safe_pos = next_last_safe_pos;
        p.airborne_since_sim_time = next_airborne_since;
        p.airborne_start_y = next_airborne_start_y;
    }
    core.push_player_pos_update(PlayerPosUpdate {
        id: player_id,
        x,
        y,
        z,
        yaw,
        pitch,
        is_sneaking,
        is_sprinting,
        dimension,
        is_dead: false,
    });
    if portal_transition {
        core.emit(ServerOutgoing::ToPlayer(
            player_id,
            ServerPacket::Teleport {
                x,
                y,
                z,
                dimension,
                teleport_id: 0,
            },
        ));
    }
}

fn find_portal_translation(
    core: &ServerCore,
    source_dim: DimensionId,
    target_dim: DimensionId,
    start: Vec3,
    translated_end: Vec3,
) -> Option<Vec3> {
    core.portals.iter().find_map(|link| {
        if link.other_frame_for(source_dim).dimension != target_dim {
            return None;
        }
        let frame = link.frame_for(source_dim);
        let translation = link.translation_from(source_dim);
        let end = translated_end - translation;
        let d0 = frame.plane_signed_dist(start);
        let d1 = frame.plane_signed_dist(end);
        if !((d0 <= 0.0 && d1 > 0.0) || (d0 >= 0.0 && d1 < 0.0)) {
            return None;
        }
        let denominator = (d0 - d1).abs();
        if denominator < 1e-6 {
            return None;
        }
        let t = (d0.abs() / denominator).clamp(0.0, 1.0);
        frame
            .contains_point_in_opening(start.lerp(end, t), 0.15)
            .then_some(translation)
    })
}

fn correct_movement(core: &mut ServerCore, player: &ServerPlayer, correction: Option<Vec3>) {
    let destination = correction.unwrap_or(Vec3::new(player.x, player.y, player.z));
    let changed = (destination.x - player.x).abs() > 0.001
        || (destination.y - player.y).abs() > 0.001
        || (destination.z - player.z).abs() > 0.001;
    if changed {
        core.update_player_pos(
            player.id,
            destination.x,
            destination.y,
            destination.z,
            player.yaw,
            player.pitch,
            player.is_sneaking,
            player.is_sprinting,
            player.is_blocking,
            player.dimension,
        );
        if let Some(p) = core.players.get_mut(&player.id) {
            p.last_tick_x = destination.x;
            p.last_tick_y = destination.y;
            p.last_tick_z = destination.z;
            p.fall_distance = 0.0;
        }
        core.push_player_pos_update(PlayerPosUpdate {
            id: player.id,
            x: destination.x,
            y: destination.y,
            z: destination.z,
            yaw: player.yaw,
            pitch: player.pitch,
            is_sneaking: player.is_sneaking,
            is_sprinting: player.is_sprinting,
            dimension: player.dimension,
            is_dead: false,
        });
    }
    let sim_time = core.sim_time;
    if let Some(p) = core.players.get_mut(&player.id) {
        p.last_move_sim_time = sim_time;
        p.horizontal_move_budget = 0.0;
        p.vertical_move_budget = 0.0;
        p.last_safe_pos = (destination.x, destination.y, destination.z);
        p.airborne_since_sim_time = None;
    }
    core.emit(ServerOutgoing::ToPlayer(
        player.id,
        ServerPacket::Teleport {
            x: destination.x,
            y: destination.y,
            z: destination.z,
            dimension: player.dimension,
            teleport_id: 0,
        },
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::math::IVec3;
    use crate::features::server::{OpsStore, PermissionLevel, ServerCoreConfig, WorldPersistence};
    use crate::features::world::{PortalAxis, PortalFrame, PortalLink};

    fn test_core() -> ServerCore {
        ServerCore::new(
            ServerCoreConfig {
                level_seed: 133742, motd: String::new(), max_players: 8, pvp: true,
                default_gamemode: 0, force_gamemode: false,
                op_permission_level: PermissionLevel::Owner, allow_spawn_command: false,
                difficulty: "normal".to_string(), view_distance: 4,
                spawn_pos: (8.5, 60.0, 8.5), level_name: "test".to_string(),
                auto_save_interval_secs: 60, skeleton_arrows_pickup: true,
                arrow_despawn_seconds: 30.0,
            },
            OpsStore::memory(PermissionLevel::Owner),
            WorldPersistence::Memory,
        )
    }

    #[test]
    fn movement_rejects_spoofed_dimensions_and_teleports() {
        let mut core = test_core();
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);

        validate_player_move(&mut core, 1, 100.0, 60.0, 8.5, 0.0, 0.0, false, false, false, 1);

        assert_eq!(core.players[&1].dimension, 0);
        assert_eq!((core.players[&1].x, core.players[&1].y, core.players[&1].z), (8.5, 60.0, 8.5));
        assert!(core.drain_outgoing().iter().any(|event| matches!(
            event,
            ServerOutgoing::ToPlayer(1, ServerPacket::Teleport { dimension: 0, .. })
        )));

        validate_player_move(&mut core, 1, 100.0, 60.0, 8.5, 0.0, 0.0, false, false, false, 0);
        assert_eq!(core.players[&1].x, 8.5);
    }

    #[test]
    fn movement_accepts_dimension_change_only_through_registered_portal() {
        let mut core = test_core();
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 51.5, 8.3), 0);
        core.portals.push(PortalLink {
            id: 1,
            overworld: PortalFrame { dimension: DimensionId::Overworld, origin: IVec3::new(8, 50, 8), width: 2, height: 3, axis: PortalAxis::X },
            rether: PortalFrame { dimension: DimensionId::Rether, origin: IVec3::new(80, 50, 80), width: 2, height: 3, axis: PortalAxis::X },
        });

        validate_player_move(&mut core, 1, 80.5, 51.5, 80.7, 0.0, 0.0, false, false, false, 1);

        assert_eq!(core.players[&1].dimension, 1);
        assert!((core.players[&1].z - 80.7).abs() < 0.001);
        assert!(core.drain_outgoing().iter().any(|event| matches!(
            event,
            ServerOutgoing::ToPlayer(1, ServerPacket::Teleport { dimension: 1, .. })
        )));
    }

    #[test]
    fn movement_rejects_noclip_and_recovers_from_hovering() {
        let mut core = test_core();
        core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
        core.world.set_block(DimensionId::Overworld, IVec3::new(9, 60, 8), BlockId::Stone);
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);

        validate_player_move(&mut core, 1, 9.5, 60.0, 8.5, 0.0, 0.0, false, false, false, 0);
        assert_eq!(core.players[&1].x, 8.5);

        core.sim_time = 2.0;
        let p = core.players.get_mut(&1).unwrap();
        p.airborne_since_sim_time = Some(0.0);
        p.airborne_start_y = 60.0;
        p.last_safe_pos = (8.5, 50.0, 8.5);
        validate_player_move(&mut core, 1, 8.5, 60.0, 8.5, 0.0, 0.0, false, false, false, 0);
        assert_eq!(core.players[&1].y, 50.0);
    }
}
