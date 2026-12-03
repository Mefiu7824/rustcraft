//! Symulacja sieci ruststone, opadającego piasku oraz przepływu wody i lawy w `ServerCore`.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{ServerPacket, WORLD_EVENT_DOOR_TOGGLE};
use crate::features::world::{DimensionId, CARDINAL_OFFSETS, CHUNK_SIZE_Y};

use super::core::{ServerCore, ServerOutgoing};
use super::portals::broadcast_dim_block_change;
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
                }
                if core.world.set_block(dim, below, BlockId::Sand) {
                    broadcast_dim_block_change(core, dim, below, BlockId::Sand);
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
    let sim_lava = core.sim.sim_tick % 3 == 0;
    for (dim, center) in centers {
        if core.sim.sim_tick % 20 == 0 {
            tick_leaf_decay(core, dim, center);
        }
        tick_fluids_around(core, dim, center, sim_lava);
    }
}

fn tick_leaf_decay(core: &mut ServerCore, dim: DimensionId, center: IVec3) {
    let mut visited = HashSet::new();
    let mut unsupported = HashSet::new();

    for dy in -10..=10 {
        for dz in -6..=6 {
            for dx in -6..=6 {
                let pos = center + IVec3::new(dx, dy, dz);
                if !core.world.get_block(dim, pos).is_leaves() {
                    continue;
                }
                visited.clear();
                let mut queue = VecDeque::from([(pos, 0i32)]);
                let mut supported = false;
                while let Some((p, dist)) = queue.pop_front() {
                    if core.world.get_block(dim, p).is_wood() {
                        supported = true;
                        break;
                    }
                    if dist >= 5 {
                        continue;
                    }
                    for off in [
                        IVec3::new(1, 0, 0),
                        IVec3::new(-1, 0, 0),
                        IVec3::new(0, 1, 0),
                        IVec3::new(0, -1, 0),
                        IVec3::new(0, 0, 1),
                        IVec3::new(0, 0, -1),
                    ] {
                        let next = p + off;
                        if visited.insert(next) {
                            let block = core.world.get_block(dim, next);
                            if block.is_wood() {
                                supported = true;
                                break;
                            }
                            if block.is_leaves() {
                                queue.push_back((next, dist + 1));
                            }
                        }
                    }
                    if supported {
                        break;
                    }
                }
                if !supported {
                    unsupported.insert(pos);
                }
            }
        }
    }

    let mut decay: Vec<IVec3> = unsupported.into_iter().collect();
    decay.sort_unstable_by_key(|p| (p.y, p.z, p.x));
    for pos in decay {
        if core.world.get_block(dim, pos).is_leaves()
            && core.world.set_block(dim, pos, BlockId::Air)
        {
            broadcast_dim_block_change(core, dim, pos, BlockId::Air);
        }
    }
}

fn tick_fluids_around(core: &mut ServerCore, dim: DimensionId, center: IVec3, sim_lava: bool) {
    let (min_y, max_y) = ((center.y - 10).max(1), (center.y + 8).min(CHUNK_SIZE_Y - 1));
    let mut spawns = Vec::new();
    let mut solidifies = Vec::new();
    let mut despawns = Vec::new();
    let mut tnts = Vec::new();
    for y in (min_y..=max_y).rev() {
        for z in (center.z - 8)..=(center.z + 8) {
            for x in (center.x - 8)..=(center.x + 8) {
                let pos = IVec3::new(x, y, z);
                let block = core.world.get_block(dim, pos);
                if block == BlockId::Tnt
                    && CARDINAL_OFFSETS
                        .iter()
                        .any(|&o| core.world.get_block(dim, pos + o) == BlockId::Lava)
                {
                    tnts.push(pos);
                    continue;
                }
                if !matches!(block, BlockId::Water | BlockId::Lava)
                    || (block == BlockId::Lava && !sim_lava)
                {
                    continue;
                }
                let level = core.sim.fluid_levels.get(&(dim, pos)).copied().unwrap_or(8);
                let below = IVec3::new(x, y - 1, z);
                let below_blk = core.world.get_block(dim, below);
                if below.y >= 0 && below_blk == BlockId::Air {
                    spawns.push((below, block, level));
                } else if block == BlockId::Water && below_blk == BlockId::Lava {
                    solidifies.push((below, BlockId::Stone));
                } else {
                    let step = if block == BlockId::Lava { 4 } else { 2 };
                    if level > step {
                        for off in [
                            IVec3::new(1, 0, 0),
                            IVec3::new(-1, 0, 0),
                            IVec3::new(0, 0, 1),
                            IVec3::new(0, 0, -1),
                        ] {
                            let np = pos + off;
                            let nb = core.world.get_block(dim, np);
                            if nb == BlockId::Air {
                                spawns.push((np, block, level - step));
                            } else if block == BlockId::Water && nb == BlockId::Lava {
                                solidifies.push((np, BlockId::Stone));
                            }
                        }
                    }
                    if level < 8 {
                        let has_higher_or_source_neighbor = [
                            IVec3::new(1, 0, 0),
                            IVec3::new(-1, 0, 0),
                            IVec3::new(0, 0, 1),
                            IVec3::new(0, 0, -1),
                            IVec3::new(0, 1, 0),
                        ]
                        .iter()
                        .any(|&off| {
                            let neighbor = pos + off;
                            core.world.get_block(dim, neighbor) == block
                                && core
                                    .sim
                                    .fluid_levels
                                    .get(&(dim, neighbor))
                                    .copied()
                                    .unwrap_or(8)
                                    > level
                        });
                        if !has_higher_or_source_neighbor {
                            despawns.push(pos);
                        }
                    }
                }
            }
        }
    }
    for tpos in tnts {
        prime_tnt(core, dim, tpos);
    }
    for (pos, blk) in solidifies {
        if core.world.set_block(dim, pos, blk) {
            broadcast_dim_block_change(core, dim, pos, blk);
        }
    }
    for (pos, blk, lvl) in spawns {
        if core.world.get_block(dim, pos) == BlockId::Air && core.world.set_block(dim, pos, blk) {
            core.sim.fluid_levels.insert((dim, pos), lvl.clamp(1, 8));
            broadcast_dim_block_change(core, dim, pos, blk);
        }
    }
    for pos in despawns {
        if matches!(
            core.world.get_block(dim, pos),
            BlockId::Water | BlockId::Lava
        ) {
            if core.world.set_block(dim, pos, BlockId::Air) {
                core.sim.fluid_levels.remove(&(dim, pos));
                broadcast_dim_block_change(core, dim, pos, BlockId::Air);
            }
        }
    }
}
