//! Symulacja sieci ruststone, opadającego piasku oraz przepływu wody i lawy w `ServerCore`.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{ServerPacket, WORLD_EVENT_DOOR_TOGGLE};
use crate::features::world::{DimensionId, CARDINAL_OFFSETS, CHUNK_SIZE_Y, CROP_MAX_STAGE};

use super::core::{ServerCore, ServerOutgoing};
use super::portals::broadcast_dim_block_change;
use super::sim_fluids::schedule_fluid_and_neighbors;
use super::simulation::prime_tnt;

pub(super) fn update_ruststone_network(
    core: &mut ServerCore,
    dim: DimensionId,
    center: IVec3,
    range: i32,
) {
    let mut sources = Vec::new();
    let mut wires = HashSet::new();
    let mut lamps = HashSet::new();
    let mut doors = HashSet::new();
    let mut tnts = Vec::new();

    for dy in -range..=range {
        for dz in -range..=range {
            for dx in -range..=range {
                let pos = center + IVec3::new(dx, dy, dz);
                match core.world.get_block(dim, pos) {
                    BlockId::RustStoneBlock
                    | BlockId::LeverOn
                    | BlockId::ButtonPressed
                    | BlockId::PressurePlatePressed => sources.push(pos),
                    BlockId::RustStone | BlockId::RustStoneWireLit => {
                        wires.insert(pos);
                    }
                    BlockId::RustStoneLamp | BlockId::RustStoneLampLit => {
                        lamps.insert(pos);
                    }
                    BlockId::Door | BlockId::DoorOpen => {
                        doors.insert(pos);
                    }
                    BlockId::Tnt => tnts.push(pos),
                    _ => {}
                }
            }
        }
    }
    let mut wire_power: HashMap<IVec3, u8> = HashMap::new();
    let mut powered_lamps = HashSet::new();
    let mut powered_doors = HashSet::new();
    let mut tnts_to_ignite = Vec::new();
    let mut queue = VecDeque::new();

    for s_pos in sources {
        for &off in &CARDINAL_OFFSETS {
            let n_pos = s_pos + off;
            if wires.contains(&n_pos) && wire_power.get(&n_pos).copied().unwrap_or(0) < 15 {
                wire_power.insert(n_pos, 15);
                queue.push_back((n_pos, 15));
            }
            if lamps.contains(&n_pos) {
                powered_lamps.insert(n_pos);
            }
            if doors.contains(&n_pos) {
                powered_doors.insert(n_pos);
            }
            if tnts.contains(&n_pos) {
                tnts_to_ignite.push(n_pos);
            }
        }
    }

    while let Some((w_pos, pwr)) = queue.pop_front() {
        for &off in &CARDINAL_OFFSETS {
            let n_pos = w_pos + off;
            if lamps.contains(&n_pos) {
                powered_lamps.insert(n_pos);
            }
            if doors.contains(&n_pos) {
                powered_doors.insert(n_pos);
            }
            if tnts.contains(&n_pos) {
                tnts_to_ignite.push(n_pos);
            }
            if pwr > 1 && wires.contains(&n_pos) {
                let npwr = pwr - 1;
                if wire_power.get(&n_pos).copied().unwrap_or(0) < npwr {
                    wire_power.insert(n_pos, npwr);
                    queue.push_back((n_pos, npwr));
                }
            }
        }
    }

    for tpos in tnts_to_ignite {
        prime_tnt(core, dim, tpos);
    }
    for w_pos in wires {
        let pwr = wire_power.get(&w_pos).copied().unwrap_or(0);
        let cur = core.world.get_block(dim, w_pos);
        let next = if pwr > 0 && cur == BlockId::RustStone {
            Some(BlockId::RustStoneWireLit)
        } else if pwr == 0 && cur == BlockId::RustStoneWireLit {
            Some(BlockId::RustStone)
        } else {
            None
        };
        if let Some(nb) = next {
            if core.world.set_block(dim, w_pos, nb) {
                broadcast_dim_block_change(core, dim, w_pos, nb);
            }
        }
    }
    for l_pos in lamps {
        let pw = powered_lamps.contains(&l_pos);
        let cur = core.world.get_block(dim, l_pos);
        let next = if pw && cur == BlockId::RustStoneLamp {
            Some(BlockId::RustStoneLampLit)
        } else if !pw && cur == BlockId::RustStoneLampLit {
            Some(BlockId::RustStoneLamp)
        } else {
            None
        };
        if let Some(nb) = next {
            if core.world.set_block(dim, l_pos, nb) {
                broadcast_dim_block_change(core, dim, l_pos, nb);
            }
        }
    }
    for d_pos in doors {
        let pw = powered_doors.contains(&d_pos);
        let cur = core.world.get_block(dim, d_pos);
        let next = if pw && cur == BlockId::Door {
            Some(BlockId::DoorOpen)
        } else if !pw && cur == BlockId::DoorOpen {
            Some(BlockId::Door)
        } else {
            None
        };
        if let Some(nb) = next {
            if core.world.set_block(dim, d_pos, nb) {
                broadcast_dim_block_change(core, dim, d_pos, nb);
                core.emit(ServerOutgoing::Broadcast(ServerPacket::WorldEvent {
                    event_kind: WORLD_EVENT_DOOR_TOGGLE,
                    dimension: dim.to_u8(),
                    x: d_pos.x as f32 + 0.5,
                    y: d_pos.y as f32 + 0.5,
                    z: d_pos.z as f32 + 0.5,
                    param: u32::from(pw),
                }));
            }
        }
    }
}

pub(super) fn tick_materials_and_farming(core: &mut ServerCore) {
    if !core.sim.active_sand.is_empty() {
        let mut active: Vec<(DimensionId, IVec3)> = core.sim.active_sand.iter().copied().collect();
        active.sort_unstable_by_key(|(_, p)| p.y);
        for (dim, from) in active {
            let below = IVec3::new(from.x, from.y - 1, from.z);
            if core.world.get_block(dim, from) == BlockId::Sand
                && below.y >= 0
                && core.world.get_block(dim, below) == BlockId::Air
            {
                if core.world.set_block(dim, from, BlockId::Air) {
                    broadcast_dim_block_change(core, dim, from, BlockId::Air);
                    schedule_fluid_and_neighbors(core, dim, from);
                }
                if core.world.set_block(dim, below, BlockId::Sand) {
                    broadcast_dim_block_change(core, dim, below, BlockId::Sand);
                    schedule_fluid_and_neighbors(core, dim, below);
                }
                core.sim.active_sand.remove(&(dim, from));
                core.sim.active_sand.insert((dim, below));
            } else {
                core.sim.active_sand.remove(&(dim, from));
            }
        }
    }

    let centers: Vec<(DimensionId, IVec3)> = core
        .players
        .values()
        .filter(|p| !p.is_dead)
        .map(|p| {
            (
                DimensionId::from_u8(p.dimension),
                IVec3::new(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32),
            )
        })
        .collect();
    let mut farming_rng =
        core.config.level_seed ^ (core.sim.sim_tick as u32).wrapping_mul(0x9E37_79B9);
    for (dim, center) in &centers {
        tick_farming_near_player(core, *dim, *center, &mut farming_rng);
    }
    for (dim, center) in centers {
        if core.sim.sim_tick % 5 == 0 {
            super::sim_leaves::tick_leaf_decay(core, dim, center);
        }
    }
}
fn tick_farming_near_player(
    core: &mut ServerCore,
    dim: DimensionId,
    center: IVec3,
    rng_state: &mut u32,
) {
    const RANDOM_TICKS_PER_CHUNK: usize = 48;
    let pcx = center.x >> 4;
    let pcz = center.z >> 4;
    for cz in (pcz - 2)..=(pcz + 2) {
        for cx in (pcx - 2)..=(pcx + 2) {
            if !core.world.has_chunk(dim, cx, cz) {
                continue;
            }
            for _ in 0..RANDOM_TICKS_PER_CHUNK {
                let pos = IVec3::new(
                    cx * 16 + (next_farming_random(rng_state) % 16) as i32,
                    1 + (next_farming_random(rng_state) % (CHUNK_SIZE_Y as u32 - 2)) as i32,
                    cz * 16 + (next_farming_random(rng_state) % 16) as i32,
                );
                tick_farming_block(core, dim, pos, &mut || next_farming_random(rng_state));
            }
        }
    }
}

fn next_farming_random(state: &mut u32) -> u32 {
    if *state == 0 {
        *state = 0x6D2B_79F5;
    }
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x ^ (x >> 16)
}

fn has_growth_light(world: &super::world_store::ServerWorld, dim: DimensionId, pos: IVec3) -> bool {
    let sky_open = ((pos.y + 1)..CHUNK_SIZE_Y).all(|y| {
        let b = world.get_block(dim, IVec3::new(pos.x, y, pos.z));
        !b.is_solid() || b.is_transparent()
    });
    if sky_open {
        return true;
    }
    for dy in -2i32..=3 {
        let y = pos.y + dy;
        if !(0..CHUNK_SIZE_Y).contains(&y) {
            continue;
        }
        for dz in -5i32..=5 {
            for dx in -5i32..=5 {
                if dx.abs() + dy.abs() + dz.abs() > 6 {
                    continue;
                }
                let b = world.get_block(dim, IVec3::new(pos.x + dx, y, pos.z + dz));
                if matches!(
                    b,
                    BlockId::Torch
                        | BlockId::Glowstone
                        | BlockId::Lava
                        | BlockId::RustStoneLampLit
                        | BlockId::FurnaceLit
                ) {
                    return true;
                }
            }
        }
    }
    false
}

pub(super) fn tick_farming_block(
    core: &mut ServerCore,
    dim: DimensionId,
    pos: IVec3,
    random: &mut impl FnMut() -> u32,
) {
    match core.world.get_block(dim, pos) {
        block @ (BlockId::Farmland | BlockId::FarmlandWet) => {
            let Some(has_water) = has_water_nearby(&core.world, dim, pos) else {
                return;
            };
            let next = if has_water && block == BlockId::Farmland {
                Some(BlockId::FarmlandWet)
            } else if !has_water && block == BlockId::FarmlandWet {
                Some(BlockId::Farmland)
            } else if !has_water
                && !matches!(
                    core.world.get_block(dim, pos + IVec3::new(0, 1, 0)),
                    BlockId::WheatCrop | BlockId::CarrotCrop | BlockId::PotatoCrop
                )
                && random() % 6 == 0
            {
                Some(BlockId::Dirt)
            } else {
                None
            };
            if let Some(next) = next {
                if core.world.set_block(dim, pos, next) {
                    broadcast_dim_block_change(core, dim, pos, next);
                }
            }
        }
        crop @ (BlockId::WheatCrop | BlockId::CarrotCrop | BlockId::PotatoCrop) => {
            let below = if pos.y > 0 {
                core.world.get_block(dim, pos + IVec3::new(0, -1, 0))
            } else {
                BlockId::Air
            };
            if !matches!(below, BlockId::Farmland | BlockId::FarmlandWet) {
                let stage = core.world.get_crop_stage(dim, pos);
                if core.world.set_block(dim, pos, BlockId::Air) {
                    broadcast_dim_block_change(core, dim, pos, BlockId::Air);
                    super::block_drops::spawn_block_drops_at(core, dim, pos, crop, stage, None);
                }
                return;
            }
            let stage = core.world.get_crop_stage(dim, pos);
            if stage >= CROP_MAX_STAGE || !has_growth_light(&core.world, dim, pos) {
                return;
            }
            let modulus = if below == BlockId::FarmlandWet { 2 } else { 4 };
            if random() % modulus == 0 {
                let next_stage = stage + 1;
                if core.world.set_crop_stage(dim, pos, next_stage) {
                    core.mark_block_dirty(dim, pos, crop, next_stage);
                }
            }
        }
        sapling @ (BlockId::Sapling
        | BlockId::SpruceSapling
        | BlockId::JungleSapling
        | BlockId::BirchSapling) => {
            let below = if pos.y > 0 {
                core.world.get_block(dim, pos + IVec3::new(0, -1, 0))
            } else {
                BlockId::Air
            };
            if !matches!(
                below,
                BlockId::Grass | BlockId::Dirt | BlockId::Farmland | BlockId::FarmlandWet
            ) {
                if core.world.set_block(dim, pos, BlockId::Air) {
                    broadcast_dim_block_change(core, dim, pos, BlockId::Air);
                    super::block_drops::spawn_block_drops_at(
                        core,
                        dim,
                        pos,
                        sapling,
                        0,
                        None,
                    );
                }
                return;
            }
            if has_growth_light(&core.world, dim, pos) && random() % 2 == 0 {
                let _ = grow_sapling_tree(core, dim, pos);
            }
        }
        _ => {}
    }
}

fn has_water_nearby(
    world: &super::world_store::ServerWorld,
    dim: DimensionId,
    pos: IVec3,
) -> Option<bool> {
    let mut unknown_chunk = false;
    for dx in -4..=4 {
        for dz in -4..=4 {
            for dy in 0..=1 {
                let check = pos + IVec3::new(dx, dy, dz);
                if !(0..CHUNK_SIZE_Y).contains(&check.y) {
                    continue;
                }
                if !world.has_chunk(dim, check.x >> 4, check.z >> 4) {
                    unknown_chunk = true;
                    continue;
                }
                if world.get_block(dim, check) == BlockId::Water {
                    return Some(true);
                }
            }
        }
    }
    (!unknown_chunk).then_some(false)
}

pub(super) fn grow_sapling_tree(core: &mut ServerCore, dim: DimensionId, pos: IVec3) -> bool {
    let sapling = core.world.get_block(dim, pos);
    let (log_blk, leaf_blk, base_h, extra_h, conical) = match sapling {
        BlockId::Sapling => (BlockId::Wood, BlockId::Leaves, 4, 2, false),
        BlockId::SpruceSapling => (BlockId::SpruceWood, BlockId::SpruceLeaves, 6, 3, true),
        BlockId::JungleSapling => (BlockId::JungleWood, BlockId::JungleLeaves, 7, 4, false),
        BlockId::BirchSapling => (BlockId::BirchWood, BlockId::BirchLeaves, 5, 2, false),
        _ => return false,
    };
    let trunk_height = base_h + (pos.x.wrapping_mul(7) ^ pos.z.wrapping_mul(13)).rem_euclid(extra_h);
    if pos.y + trunk_height + 2 >= CHUNK_SIZE_Y {
        return false;
    }
    let min_cx = (pos.x - 2) >> 4;
    let max_cx = (pos.x + 2) >> 4;
    let min_cz = (pos.z - 2) >> 4;
    let max_cz = (pos.z + 2) >> 4;
    for cx in min_cx..=max_cx {
        for cz in min_cz..=max_cz {
            if !core.world.has_chunk(dim, cx, cz) {
                return false;
            }
        }
    }
    for dy in 1..=trunk_height {
        let check = core.world.get_block(dim, pos + IVec3::new(0, dy, 0));
        if check != BlockId::Air && !check.is_leaves() {
            return false;
        }
    }
    for dy in 0..trunk_height {
        let trunk = pos + IVec3::new(0, dy, 0);
        if !core.world.set_block(dim, trunk, log_blk) {
            crate::log_warn!("WORLD", "Could not grow sapling tree at {:?}", pos);
            return false;
        }
        broadcast_dim_block_change(core, dim, trunk, log_blk);
    }
    if conical {
        for dy in 0..=4 {
            let y = pos.y + trunk_height - 3 + dy;
            let r: i32 = match dy {
                0 | 1 => 2,
                2 | 3 => 1,
                _ => 0,
            };
            for dx in -r..=r {
                for dz in -r..=r {
                    if r == 2 && dx.abs() == 2 && dz.abs() == 2 {
                        continue;
                    }
                    let leaf = IVec3::new(pos.x + dx, y, pos.z + dz);
                    if core.world.get_block(dim, leaf) == BlockId::Air
                        && core.world.set_block(dim, leaf, leaf_blk)
                    {
                        broadcast_dim_block_change(core, dim, leaf, leaf_blk);
                    }
                }
            }
        }
    } else {
        for dx in -2..=2 {
            for dz in -2..=2 {
                for dy in 0..=2 {
                    if dx * dx + dz * dz + (dy - 1) * (dy - 1) * 2 > 6 {
                        continue;
                    }
                    let leaf = IVec3::new(pos.x + dx, pos.y + trunk_height - 1 + dy, pos.z + dz);
                    if core.world.get_block(dim, leaf) == BlockId::Air
                        && core.world.set_block(dim, leaf, leaf_blk)
                    {
                        broadcast_dim_block_change(core, dim, leaf, leaf_blk);
                    }
                }
            }
        }
    }
    true
}
