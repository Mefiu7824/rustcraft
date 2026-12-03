//! Autorytatywne wykrywanie nacisku płytek przez graczy i moby.
//! Mutuje płytki oraz sieć ruststone i emituje aktualizacje bloków i dźwięku.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{ServerPacket, WORLD_EVENT_CLICK};
use crate::features::physics::constants::{
    CROUCH_EYE_OFFSET, PLAYER_HALF_WIDTH, STANDING_EYE_OFFSET,
};
use crate::features::world::DimensionId;

use super::core::{ServerCore, ServerOutgoing};
use super::portals::broadcast_dim_block_change;
use super::sim_blocks::update_ruststone_network;

pub(super) fn tick_pressure_plates(core: &mut ServerCore) {
    let mut entities = Vec::new();
    for player in core.players.values().filter(|player| !player.is_dead) {
        let eye_offset = if player.is_sneaking {
            CROUCH_EYE_OFFSET
        } else {
            STANDING_EYE_OFFSET
        };
        entities.push((
            DimensionId::from_u8(player.dimension),
            Vec3::new(player.x, player.y - eye_offset, player.z),
            PLAYER_HALF_WIDTH,
        ));
    }

    for dim in [DimensionId::Overworld, DimensionId::Rether] {
        for mob in &core.entities.mob_manager(dim).mobs {
            if !mob.is_dead {
                entities.push((dim, mob.pos, mob.kind.half_width()));
            }
        }
    }

    let mut candidates = core.sim.active_pressure_plates.clone();
    for (dim, feet, _) in &entities {
        let x = feet.x.floor() as i32;
        let y = feet.y.floor() as i32;
        let z = feet.z.floor() as i32;
        for dy in -1..=0 {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let pos = IVec3::new(x + dx, y + dy, z + dz);
                    if matches!(
                        core.world.get_block(*dim, pos),
                        BlockId::PressurePlate | BlockId::PressurePlatePressed
                    ) {
                        candidates.insert((*dim, pos));
                    }
                }
            }
        }
    }

    for (dim, pos) in candidates {
        let block = core.world.get_block(dim, pos);
        let occupied = entities.iter().any(|(entity_dim, feet, half_width)| {
            *entity_dim == dim && entity_on_pressure_plate(pos, *feet, *half_width)
        });
        let (block, pressed) = match (block, occupied) {
            (BlockId::PressurePlate, true) => (BlockId::PressurePlatePressed, true),
            (BlockId::PressurePlatePressed, true) => {
                core.sim.active_pressure_plates.insert((dim, pos));
                continue;
            }
            (BlockId::PressurePlatePressed, false) => (BlockId::PressurePlate, false),
            _ => {
                core.sim.active_pressure_plates.remove(&(dim, pos));
                continue;
            }
        };
        if !core.world.set_block(dim, pos, block) {
            continue;
        }
        let key = (dim, pos);
        if pressed {
            core.sim.active_pressure_plates.insert(key);
        } else {
            core.sim.active_pressure_plates.remove(&key);
        }
        broadcast_dim_block_change(core, dim, pos, block);
        core.emit(ServerOutgoing::Broadcast(ServerPacket::WorldEvent {
            event_kind: WORLD_EVENT_CLICK,
            dimension: dim.to_u8(),
            x: pos.x as f32 + 0.5,
            y: pos.y as f32 + 0.5,
            z: pos.z as f32 + 0.5,
            param: u32::from(pressed),
        }));
        update_ruststone_network(core, dim, pos, 16);
    }
}

fn entity_on_pressure_plate(pos: IVec3, feet: Vec3, half_width: f32) -> bool {
    let x = pos.x as f32;
    let z = pos.z as f32;
    feet.x + half_width > x
        && feet.x - half_width < x + 1.0
        && feet.z + half_width > z
        && feet.z - half_width < z + 1.0
        && (feet.y.floor() as i32 == pos.y || (feet.y - 0.2).floor() as i32 == pos.y)
}
