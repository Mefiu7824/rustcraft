//! Autorytatywna, kolejkowa symulacja płynów (`Water`, `Lava`) w `ServerCore`.
//! Obsługuje opadanie, zanik poziomów po usunięciu źródła, nieskończone źródła 2x2 i reakcję lawy z wodą.

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::world::{Chunk, DimensionId, World, CARDINAL_OFFSETS, CHUNK_SIZE_Y};

use super::core::ServerCore;
use super::simulation::prime_tnt;

const MAX_FLUID_UPDATES_PER_TICK: usize = 512;
const HORIZ_OFFSETS: [IVec3; 4] = [
    IVec3::new(1, 0, 0),
    IVec3::new(-1, 0, 0),
    IVec3::new(0, 0, 1),
    IVec3::new(0, 0, -1),
];

pub(super) fn schedule_fluid_and_neighbors(core: &mut ServerCore, dim: DimensionId, pos: IVec3) {
    let mut positions = [pos; 7];
    for (i, &off) in CARDINAL_OFFSETS.iter().enumerate() {
        positions[i + 1] = pos + off;
    }
    for target in positions {
        if (target.y as u32) >= CHUNK_SIZE_Y as u32 {
            continue;
        }
        let delay = if core.world.get_block(dim, target) == BlockId::Lava
            && dim != DimensionId::Rether
        {
            15
        } else {
            5
        };
        let due = core.sim.sim_tick.saturating_add(delay);
        if core.sim.fluid_queued.insert((due, dim, target)) {
            core.sim.fluid_queue.push_back((due, dim, target));
        }
    }
}

pub(super) fn tick_scheduled_fluids(core: &mut ServerCore) {
    let now = core.sim.sim_tick;
    let total = core.sim.fluid_queue.len();
    let mut processed = 0usize;
    for _ in 0..total {
        let Some((due, dim, pos)) = core.sim.fluid_queue.pop_front() else {
            break;
        };
        if due > now {
            core.sim.fluid_queue.push_back((due, dim, pos));
            continue;
        }
        core.sim.fluid_queued.remove(&(due, dim, pos));
        if processed >= MAX_FLUID_UPDATES_PER_TICK {
            let next_due = now.saturating_add(1);
            if core.sim.fluid_queued.insert((next_due, dim, pos)) {
                core.sim.fluid_queue.push_back((next_due, dim, pos));
            }
            continue;
        }
        processed += 1;
        step_fluid_cell(core, dim, pos);
    }
}

fn step_fluid_cell(core: &mut ServerCore, dim: DimensionId, pos: IVec3) {
    if (pos.y as u32) >= CHUNK_SIZE_Y as u32 {
        return;
    }
    let (cx, cz, _, _) = World::world_to_chunk(pos.x, pos.z);
    if !core.world.has_chunk(dim, cx, cz) {
        return;
    }
    let block = core.world.get_block(dim, pos);
    if !matches!(block, BlockId::Water | BlockId::Lava) {
        return;
    }
    if block == BlockId::Lava {
        for &off in &CARDINAL_OFFSETS {
            if core.world.get_block(dim, pos + off) == BlockId::Tnt {
                prime_tnt(core, dim, pos + off);
            }
        }
    }

    let decay_step = if block == BlockId::Lava && dim == DimensionId::Overworld {
        2u8
    } else {
        1u8
    };
    let meta = core.world.get_fluid_meta(dim, pos);
    let (mut cur_level, mut cur_falling) = Chunk::unpack_fluid_meta(meta);

    if cur_level < 8 || cur_falling {
        let (target_level, target_falling) = recompute_flowing(core, dim, pos, block, decay_step);
        if target_level == 0 {
            if core.world.set_block(dim, pos, BlockId::Air) {
                core.mark_block_dirty(dim, pos, BlockId::Air, 0);
                schedule_fluid_and_neighbors(core, dim, pos);
            }
            return;
        }
        if (target_level, target_falling) != (cur_level, cur_falling) {
            let new_meta = Chunk::pack_fluid_meta(target_level, target_falling);
            core.world.set_fluid_meta(dim, pos, new_meta);
            core.mark_block_dirty(dim, pos, block, new_meta);
            schedule_fluid_and_neighbors(core, dim, pos);
            cur_level = target_level;
            cur_falling = target_falling;
        }
    }

    let blocked_below = try_flow_down(core, dim, pos, block);
    if blocked_below || (cur_level == 8 && !cur_falling) {
        let next_level = cur_level.saturating_sub(decay_step);
        if next_level > 0 {
            flow_horizontal(core, dim, pos, block, next_level);
        }
    }
}

fn recompute_flowing(
    core: &ServerCore,
    dim: DimensionId,
    pos: IVec3,
    block: BlockId,
    decay_step: u8,
) -> (u8, bool) {
    if block == BlockId::Water && pos.y > 0 {
        let horiz_sources = HORIZ_OFFSETS
            .iter()
            .filter(|&&off| {
                let np = pos + off;
                core.world.get_block(dim, np) == BlockId::Water
                    && core.world.get_fluid_meta(dim, np) == 0
            })
            .count();
        let below = pos - IVec3::new(0, 1, 0);
        let below_blk = core.world.get_block(dim, below);
        let below_support = below_blk.is_solid()
            || (below_blk == BlockId::Water && core.world.get_fluid_meta(dim, below) == 0);
        if horiz_sources >= 2 && below_support {
            return (8, false);
        }
    }

    let above_pos = pos + IVec3::new(0, 1, 0);
    let above_blk = if above_pos.y < CHUNK_SIZE_Y {
        core.world.get_block(dim, above_pos)
    } else {
        BlockId::Air
    };
    let above_same = above_blk == block
        || (block == BlockId::Water && matches!(above_blk, BlockId::Kelp | BlockId::Seagrass));
    if above_same {
        return (8, true);
    }

    let mut max_nb = 0u8;
    for &off in &HORIZ_OFFSETS {
        let np = pos + off;
        if core.world.get_block(dim, np) == block {
            let (lvl, falling) = Chunk::unpack_fluid_meta(core.world.get_fluid_meta(dim, np));
            let effective = if falling { 8 } else { lvl };
            max_nb = max_nb.max(effective);
        }
    }
    (max_nb.saturating_sub(decay_step), false)
}

fn try_flow_down(core: &mut ServerCore, dim: DimensionId, pos: IVec3, block: BlockId) -> bool {
    if pos.y <= 0 {
        return true;
    }
    let below_pos = pos - IVec3::new(0, 1, 0);
    let below = core.world.get_block(dim, below_pos);
    if block == BlockId::Water && below == BlockId::Lava {
        let res = if core.world.get_fluid_meta(dim, below_pos) == 0 {
            BlockId::Obsidian
        } else {
            BlockId::Cobblestone
        };
        if core.world.set_block(dim, below_pos, res) {
            core.mark_block_dirty(dim, below_pos, res, 0);
            schedule_fluid_and_neighbors(core, dim, below_pos);
        }
        return true;
    }
    if block == BlockId::Lava && below == BlockId::Water {
        if core.world.set_block(dim, below_pos, BlockId::Stone) {
            core.mark_block_dirty(dim, below_pos, BlockId::Stone, 0);
            schedule_fluid_and_neighbors(core, dim, below_pos);
        }
        return true;
    }
    let falling_meta = Chunk::pack_fluid_meta(8, true);
    if below == BlockId::Air {
        if core.world.set_block(dim, below_pos, block) {
            core.world.set_fluid_meta(dim, below_pos, falling_meta);
            core.mark_block_dirty(dim, below_pos, block, falling_meta);
            schedule_fluid_and_neighbors(core, dim, below_pos);
        }
        return false;
    }
    if below == block {
        let below_meta = core.world.get_fluid_meta(dim, below_pos);
        if below_meta != 0 && below_meta != falling_meta {
            core.world.set_fluid_meta(dim, below_pos, falling_meta);
            core.mark_block_dirty(dim, below_pos, block, falling_meta);
            schedule_fluid_and_neighbors(core, dim, below_pos);
        }
        return false;
    }
    true
}

fn flow_horizontal(
    core: &mut ServerCore,
    dim: DimensionId,
    pos: IVec3,
    block: BlockId,
    next_level: u8,
) {
    let next_meta = Chunk::pack_fluid_meta(next_level, false);
    for &off in &HORIZ_OFFSETS {
        let npos = pos + off;
        let (cx, cz, _, _) = World::world_to_chunk(npos.x, npos.z);
        if !core.world.has_chunk(dim, cx, cz) {
            continue;
        }
        let nb = core.world.get_block(dim, npos);
        if block == BlockId::Water && nb == BlockId::Lava {
            let res = if core.world.get_fluid_meta(dim, npos) == 0 {
                BlockId::Obsidian
            } else {
                BlockId::Cobblestone
            };
            if core.world.set_block(dim, npos, res) {
                core.mark_block_dirty(dim, npos, res, 0);
                schedule_fluid_and_neighbors(core, dim, npos);
            }
        } else if block == BlockId::Lava && nb == BlockId::Water {
            if core.world.set_block(dim, npos, BlockId::Cobblestone) {
                core.mark_block_dirty(dim, npos, BlockId::Cobblestone, 0);
                schedule_fluid_and_neighbors(core, dim, npos);
            }
        } else if nb == BlockId::Air {
            if core.world.set_block(dim, npos, block) {
                core.world.set_fluid_meta(dim, npos, next_meta);
                core.mark_block_dirty(dim, npos, block, next_meta);
                schedule_fluid_and_neighbors(core, dim, npos);
            }
        } else if nb == block {
            let (nb_lvl, nb_falling) =
                Chunk::unpack_fluid_meta(core.world.get_fluid_meta(dim, npos));
            if !nb_falling && nb_lvl < next_level {
                core.world.set_fluid_meta(dim, npos, next_meta);
                core.mark_block_dirty(dim, npos, block, next_meta);
                schedule_fluid_and_neighbors(core, dim, npos);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::server::{OpsStore, PermissionLevel, ServerCoreConfig, WorldPersistence};

    fn fluid_core() -> ServerCore {
        let cfg = ServerCoreConfig {
            level_seed: 123, motd: String::new(), max_players: 4, pvp: true,
            default_gamemode: 0, force_gamemode: false, op_permission_level: PermissionLevel::Owner,
            allow_spawn_command: false, difficulty: "normal".into(), view_distance: 4,
            spawn_pos: (8.5, 52.0, 8.5), level_name: "fluid_test".into(),
            auto_save_interval_secs: 60, skeleton_arrows_pickup: true, arrow_despawn_seconds: 30.0,
            ..ServerCoreConfig::default()
        };
        let mut core = ServerCore::new(cfg, OpsStore::memory(PermissionLevel::Owner), WorldPersistence::Memory);
        for dim in [DimensionId::Overworld, DimensionId::Rether] {
            for cx in -1..=1 {
                for cz in -1..=1 {
                    core.world.ensure_chunk_sync(dim, cx, cz);
                    for lx in 0..16 {
                        for lz in 0..16 {
                            let (wx, wz) = (cx * 16 + lx, cz * 16 + lz);
                            core.world.set_block(dim, IVec3::new(wx, 49, wz), BlockId::Stone);
                            for y in 50..=60 {
                                core.world.set_block(dim, IVec3::new(wx, y, wz), BlockId::Air);
                            }
                        }
                    }
                }
            }
        }
        core
    }

    #[test]
    fn water_spreads_seven_blocks_with_decreasing_levels() {
        let mut core = fluid_core();
        let src = IVec3::new(8, 50, 8);
        core.world.set_block(DimensionId::Overworld, src, BlockId::Water);
        schedule_fluid_and_neighbors(&mut core, DimensionId::Overworld, src);
        for _ in 0..45 { core.tick(0.05); }
        for d in 1..=7 {
            let p = IVec3::new(8 + d, 50, 8);
            assert_eq!(core.world.get_block(DimensionId::Overworld, p), BlockId::Water);
            assert_eq!(Chunk::unpack_fluid_meta(core.world.get_fluid_meta(DimensionId::Overworld, p)).0, (8 - d) as u8);
        }
        assert_eq!(core.world.get_block(DimensionId::Overworld, IVec3::new(16, 50, 8)), BlockId::Air);
    }

    #[test]
    fn lava_spreads_three_blocks_in_overworld_and_seven_in_rether() {
        let mut core = fluid_core();
        let pos = IVec3::new(8, 50, 8);
        core.world.set_block(DimensionId::Overworld, pos, BlockId::Lava);
        schedule_fluid_and_neighbors(&mut core, DimensionId::Overworld, pos);
        core.world.set_block(DimensionId::Rether, pos, BlockId::Lava);
        schedule_fluid_and_neighbors(&mut core, DimensionId::Rether, pos);
        for _ in 0..80 { core.tick(0.05); }
        for d in 1..=3 {
            let p = IVec3::new(8 + d, 50, 8);
            assert_eq!(core.world.get_block(DimensionId::Overworld, p), BlockId::Lava);
            assert_eq!(Chunk::unpack_fluid_meta(core.world.get_fluid_meta(DimensionId::Overworld, p)).0, (8 - d * 2) as u8);
        }
        assert_eq!(core.world.get_block(DimensionId::Overworld, IVec3::new(12, 50, 8)), BlockId::Air);
        for d in 1..=7 {
            let p = IVec3::new(8 + d, 50, 8);
            assert_eq!(core.world.get_block(DimensionId::Rether, p), BlockId::Lava);
            assert_eq!(Chunk::unpack_fluid_meta(core.world.get_fluid_meta(DimensionId::Rether, p)).0, (8 - d) as u8);
        }
        assert_eq!(core.world.get_block(DimensionId::Rether, IVec3::new(16, 50, 8)), BlockId::Air);
    }

    #[test]
    fn removing_water_source_drains_horizontal_and_falling_columns_completely() {
        let mut core = fluid_core();
        let src = IVec3::new(8, 53, 8);
        core.world.set_block(DimensionId::Overworld, src, BlockId::Water);
        schedule_fluid_and_neighbors(&mut core, DimensionId::Overworld, src);
        for _ in 0..60 { core.tick(0.05); }
        assert_eq!(core.world.get_block(DimensionId::Overworld, IVec3::new(8, 50, 8)), BlockId::Water);
        assert_eq!(core.world.get_block(DimensionId::Overworld, IVec3::new(11, 50, 8)), BlockId::Water);

        core.world.set_block(DimensionId::Overworld, src, BlockId::Air);
        schedule_fluid_and_neighbors(&mut core, DimensionId::Overworld, src);
        for _ in 0..180 { core.tick(0.05); }
        for y in 50..=53 {
            for x in 1..=15 {
                assert_eq!(core.world.get_block(DimensionId::Overworld, IVec3::new(x, y, 8)), BlockId::Air, "stale at ({x},{y},8)");
            }
        }
    }

    #[test]
    fn two_adjacent_water_sources_form_infinite_source_over_solid_block() {
        let mut core = fluid_core();
        let (s1, s2, mid) = (IVec3::new(7, 50, 8), IVec3::new(9, 50, 8), IVec3::new(8, 50, 8));
        core.world.set_block(DimensionId::Overworld, s1, BlockId::Water);
        core.world.set_block(DimensionId::Overworld, s2, BlockId::Water);
        schedule_fluid_and_neighbors(&mut core, DimensionId::Overworld, s1);
        schedule_fluid_and_neighbors(&mut core, DimensionId::Overworld, s2);
        for _ in 0..20 { core.tick(0.05); }
        assert_eq!(core.world.get_block(DimensionId::Overworld, mid), BlockId::Water);
        assert_eq!(core.world.get_fluid_meta(DimensionId::Overworld, mid), 0);
    }
}
