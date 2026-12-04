//! Walidacja kopania, stawiania bloków i efektów kaskadowych w `ServerCore`.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;
use crate::features::world::{DimensionId, CARDINAL_OFFSETS, CHUNK_SIZE_Y};

use super::core::{ServerCore, ServerOutgoing};
use super::inventory_auth::{consume_prefer_selected, damage_held_tool, emit_inventory_sync};
use super::portals::broadcast_dim_block_change;
use super::sim_interact::on_block_changed;

fn revert_client_block(
    core: &mut ServerCore,
    player_id: u32,
    dim: DimensionId,
    pos: IVec3,
    prev_block: BlockId,
) {
    core.emit(ServerOutgoing::ToPlayer(
        player_id,
        ServerPacket::BlockChange {
            x: pos.x,
            y: pos.y,
            z: pos.z,
            block: prev_block.to_u8(),
            meta: 0,
            dimension: dim.to_u8(),
        },
    ));
    emit_inventory_sync(core, player_id);
}

fn required_item_for_placement(
    core: &ServerCore,
    dim: DimensionId,
    pos: IVec3,
    prev_block: BlockId,
    new_block: BlockId,
) -> Option<Option<BlockId>> {
    if !matches!(prev_block, BlockId::Air | BlockId::Water) {
        return None;
    }
    match new_block {
        BlockId::WheatCrop => Some(Some(BlockId::WheatSeeds)),
        BlockId::CarrotCrop => Some(Some(BlockId::Carrot)),
        BlockId::PotatoCrop => Some(Some(BlockId::Potato)),
        BlockId::Door => {
            let below_door = pos.y > 0 && core.world.get_block(dim, pos - IVec3::new(0, 1, 0)) == BlockId::Door;
            let above_door = core.world.get_block(dim, pos + IVec3::new(0, 1, 0)) == BlockId::Door;
            if below_door ^ above_door {
                Some(None)
            } else {
                Some(Some(BlockId::Door))
            }
        }
        BlockId::Bed => {
            let has_bed_neighbor = CARDINAL_OFFSETS
                .iter()
                .filter(|o| o.y == 0)
                .any(|&o| core.world.get_block(dim, pos + o) == BlockId::Bed);
            if has_bed_neighbor {
                Some(None)
            } else {
                Some(Some(BlockId::Bed))
            }
        }
        b if b.is_placeable() => Some(Some(b)),
        _ => None,
    }
}

/// Weryfikuje zmianę bloku gracza (czas kopania, posiadanie bloku/motyki, odejmowanie z ekwipunku).
/// Zwraca `Ok(false)` jeśli blok jest identyczny (no-op po kaskadzie).
pub(super) fn validate_block_change(
    core: &mut ServerCore,
    player_id: u32,
    dim: DimensionId,
    pos: IVec3,
    prev_block: BlockId,
    new_block: BlockId,
) -> Result<bool, &'static str> {
    if prev_block == new_block {
        return Ok(false);
    }
    let (gamemode, held, offhand, mining_state) = {
        let p = core.players.get(&player_id).ok_or("Unknown player")?;
        (
            p.gamemode,
            p.held_block(),
            p.inventory.offhand.map(|s| s.block),
            p.mining_state,
        )
    };
    if gamemode == 1 {
        return Ok(true);
    }

    // Oranie motyką (Grass/Dirt -> Farmland)
    if new_block == BlockId::Farmland && matches!(prev_block, BlockId::Dirt | BlockId::Grass) {
        if held.is_some_and(|b| b.is_hoe()) {
            return Ok(true);
        }
        revert_client_block(core, player_id, dim, pos, prev_block);
        return Err("Tilling requires a hoe");
    }

    // Kopanie / niszczenie bloku
    if matches!(new_block, BlockId::Air | BlockId::Water)
        && !matches!(prev_block, BlockId::Air | BlockId::Water | BlockId::Lava)
    {
        let expected = prev_block.break_time_with_tool(held);
        if expected.is_infinite() {
            revert_client_block(core, player_id, dim, pos, prev_block);
            return Err("Unbreakable block");
        }
        if expected > 0.08 {
            let valid_timer = mining_state.is_some_and(|(m_dim, m_pos, started)| {
                m_dim == dim
                    && m_pos == pos
                    && (core.sim_time - started) >= (expected as f64) * 0.65
            });
            if !valid_timer {
                revert_client_block(core, player_id, dim, pos, prev_block);
                return Err("Mining completed too fast");
            }
        }
        if let Some(p) = core.players.get_mut(&player_id) {
            p.mining_state = None;
        }
        if prev_block != BlockId::Tnt || held != Some(BlockId::FlintAndSteel) {
            let _ = damage_held_tool(core, player_id, 1);
        }
        return Ok(true);
    }

    // Stawianie bloku / siew
    let Some(cost) = required_item_for_placement(core, dim, pos, prev_block, new_block) else {
        revert_client_block(core, player_id, dim, pos, prev_block);
        return Err("Illegal block placement");
    };
    if let Some(needed) = cost {
        let ok = if held == Some(needed) || offhand == Some(needed) {
            consume_prefer_selected(core, player_id, needed)
        } else {
            false
        };
        if !ok {
            revert_client_block(core, player_id, dim, pos, prev_block);
            return Err("Missing required block in hand/offhand");
        }
        emit_inventory_sync(core, player_id);
    }
    Ok(true)
}

/// Kaskadowe niszczenie bloków wieloblokowych (Door, Bed, Kelp powyżej) po stronie serwera.
pub(super) fn cascade_broken_blocks(
    core: &mut ServerCore,
    player_id: u32,
    dim: DimensionId,
    pos: IVec3,
    prev_block: BlockId,
) {
    let is_survival = core.players.get(&player_id).is_some_and(|p| p.gamemode == 0);
    match prev_block {
        BlockId::Door | BlockId::DoorOpen => {
            for dy in [1, -1] {
                let nb = pos + IVec3::new(0, dy, 0);
                if matches!(core.world.get_block(dim, nb), BlockId::Door | BlockId::DoorOpen)
                    && core.world.set_block(dim, nb, BlockId::Air)
                {
                    broadcast_dim_block_change(core, dim, nb, BlockId::Air);
                    on_block_changed(core, dim, nb, prev_block, BlockId::Air);
                }
            }
        }
        BlockId::Bed => {
            for off in CARDINAL_OFFSETS {
                if off.y != 0 {
                    continue;
                }
                let nb = pos + off;
                if core.world.get_block(dim, nb) == BlockId::Bed
                    && core.world.set_block(dim, nb, BlockId::Air)
                {
                    broadcast_dim_block_change(core, dim, nb, BlockId::Air);
                    on_block_changed(core, dim, nb, BlockId::Bed, BlockId::Air);
                }
            }
        }
        BlockId::Kelp => {
            let mut cy = pos.y + 1;
            while cy < CHUNK_SIZE_Y {
                let kp = IVec3::new(pos.x, cy, pos.z);
                if core.world.get_block(dim, kp) != BlockId::Kelp {
                    break;
                }
                let rep = if cy <= 20 { BlockId::Water } else { BlockId::Air };
                if core.world.set_block(dim, kp, rep) {
                    broadcast_dim_block_change(core, dim, kp, rep);
                    if is_survival {
                        let dpos = Vec3::new(kp.x as f32 + 0.5, kp.y as f32 + 0.5, kp.z as f32 + 0.5);
                        let rx = ((cy as f32) * 13.0).sin() * 1.2;
                        let rz = ((cy as f32) * 17.0).cos() * 1.2;
                        core.entities
                            .spawn_item(dim, dpos, Vec3::new(rx, 2.8, rz), BlockId::Kelp, 1);
                    }
                }
                cy += 1;
            }
        }
        BlockId::Farmland | BlockId::FarmlandWet | BlockId::Dirt | BlockId::Grass => {
            let above = pos + IVec3::new(0, 1, 0);
            if above.y < CHUNK_SIZE_Y {
                let above_blk = core.world.get_block(dim, above);
                let pop_crop = matches!(prev_block, BlockId::Farmland | BlockId::FarmlandWet)
                    && above_blk.is_crop();
                let pop_sapling = above_blk == BlockId::Sapling;
                if pop_crop || pop_sapling {
                    let above_meta = core.world.get_fluid_meta(dim, above);
                    if core.world.set_block(dim, above, BlockId::Air) {
                        broadcast_dim_block_change(core, dim, above, BlockId::Air);
                        if is_survival {
                            super::block_drops::spawn_block_drops_at(
                                core, dim, above, above_blk, above_meta, None,
                            );
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

impl ServerCore {
    pub fn handle_start_mining(&mut self, id: u32, dimension: u8, x: i32, y: i32, z: i32) {
        let now = self.sim_time;
        if let Some(p) = self.players.get_mut(&id) {
            if !p.is_dead && p.dimension == dimension {
                p.mining_state = Some((
                    DimensionId::from_u8(dimension),
                    IVec3::new(x, y, z),
                    now,
                ));
            }
        }
    }
}
