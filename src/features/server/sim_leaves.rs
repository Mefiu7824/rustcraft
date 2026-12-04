//! Server-authoritative leaf support checks and decay.
//! Mutates unsupported leaf blocks and broadcasts their removal.

use std::collections::{HashSet, VecDeque};

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::world::DimensionId;

use super::core::ServerCore;
use super::portals::broadcast_dim_block_change;

pub(super) fn tick_leaf_decay(core: &mut ServerCore, dim: DimensionId, center: IVec3) {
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
    decay.sort_unstable_by_key(|pos| (pos.y, pos.z, pos.x));
    for pos in decay {
        let leaf_block = core.world.get_block(dim, pos);
        if leaf_block.is_leaves() && core.world.set_block(dim, pos, BlockId::Air) {
            broadcast_dim_block_change(core, dim, pos, BlockId::Air);
            super::block_drops::spawn_block_drops_at(core, dim, pos, leaf_block, 0, None);
        }
    }
}
