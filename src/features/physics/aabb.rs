//! Voxel AABB collision probes, ladder overlap tests, and ray-AABB intersection.
//! Pure geometric queries against loaded `World` chunks without mutating game state.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::{
    door_aabb, iron_bars_aabb, BlockId, STAIR_FACING_EAST, STAIR_FACING_SOUTH, STAIR_FACING_WEST,
};
use crate::features::world::{World, CHUNK_SIZE_Y};

use super::constants::PLAYER_HALF_WIDTH;

/// Checks whether a block at grid coordinate `place_pos` intersects the player's bounding box.
pub fn block_intersects_player(place_pos: IVec3, eye_pos: Vec3, eye_offset: f32, height: f32) -> bool {
    let half = PLAYER_HALF_WIDTH;
    let feet_y = eye_pos.y - eye_offset;
    let p_min_x = eye_pos.x - half;
    let p_max_x = eye_pos.x + half;
    let p_min_y = feet_y;
    let p_max_y = feet_y + height;
    let p_min_z = eye_pos.z - half;
    let p_max_z = eye_pos.z + half;

    let b_min_x = place_pos.x as f32;
    let b_max_x = (place_pos.x + 1) as f32;
    let b_min_y = place_pos.y as f32;
    let b_max_y = (place_pos.y + 1) as f32;
    let b_min_z = place_pos.z as f32;
    let b_max_z = (place_pos.z + 1) as f32;

    p_min_x < b_max_x
        && p_max_x > b_min_x
        && p_min_y < b_max_y
        && p_max_y > b_min_y
        && p_min_z < b_max_z
        && p_max_z > b_min_z
}

/// Returns `true` if any solid part of the entity's AABB intersects a `BlockId::Ladder`.
pub fn player_touches_ladder(world: &World, feet: Vec3, half: f32, height: f32) -> bool {
    let eps = 1e-4;
    let x0 = (feet.x - half).floor() as i32;
    let x1 = (feet.x + half - eps).floor() as i32;
    let y0 = feet.y.floor().max(0.0) as i32;
    let y1 = (feet.y + height - eps).floor() as i32;
    let z0 = (feet.z - half).floor() as i32;
    let z1 = (feet.z + half - eps).floor() as i32;

    (x0..=x1).any(|x| {
        (y0..=y1).any(|y| {
            (z0..=z1).any(|z| world.get_block(IVec3::new(x, y, z)) == BlockId::Ladder)
        })
    })
}

/// Checks whether AABB `[min, max]` overlaps a stair block's lower slab or oriented upper step.
#[inline]
pub fn stair_collides(bx: i32, by: i32, bz: i32, meta: u8, min: Vec3, max: Vec3) -> bool {
    let x = bx as f32;
    let y = by as f32;
    let z = bz as f32;
    // Lower half-slab `[x..x+1, y..y+0.5, z..z+1]`
    if min.y < y + 0.5 && max.y > y {
        return true;
    }
    // Upper half-step `[ux0..ux1, y+0.5..y+1.0, uz0..uz1]`
    if min.y < y + 1.0 && max.y > y + 0.5 {
        let (ux0, ux1, uz0, uz1) = match meta & 0x03 {
            STAIR_FACING_SOUTH => (x, x + 1.0, z + 0.5, z + 1.0),
            STAIR_FACING_WEST => (x, x + 0.5, z, z + 1.0),
            STAIR_FACING_EAST => (x + 0.5, x + 1.0, z, z + 1.0),
            _ => (x, x + 1.0, z, z + 0.5),
        };
        return min.x < ux1 && max.x > ux0 && min.z < uz1 && max.z > uz0;
    }
    false
}

#[inline]
pub(super) fn aabb_overlaps(a_min: Vec3, a_max: Vec3, b_min: Vec3, b_max: Vec3) -> bool {
    a_min.x < b_max.x
        && a_max.x > b_min.x
        && a_min.y < b_max.y
        && a_max.y > b_min.y
        && a_min.z < b_max.z
        && a_max.z > b_min.z
}

/// Returns the world-space selection/crack AABB `(min, max)` for the block at `pos`.
pub fn block_bounds(world: &World, pos: IVec3) -> (Vec3, Vec3) {
    let b = world.get_block(pos);
    if matches!(b, BlockId::Door | BlockId::DoorOpen) {
        return door_aabb(pos.x, pos.y, pos.z, b == BlockId::DoorOpen, |qx, qy, qz| {
            world.get_block(IVec3::new(qx, qy, qz))
        });
    }
    if b == BlockId::IronBars {
        return iron_bars_aabb(pos.x, pos.y, pos.z, |qx, qy, qz| {
            world.get_block(IVec3::new(qx, qy, qz))
        });
    }
    let min = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32);
    let max_y = if b.is_half_block() {
        pos.y as f32 + 0.5
    } else {
        pos.y as f32 + 1.0
    };
    (min, Vec3::new(pos.x as f32 + 1.0, max_y, pos.z as f32 + 1.0))
}

/// Checks whether the world-space AABB `[min, max]` collides with any solid, stair, door, or half-block voxel.
pub fn box_collides(world: &World, min: Vec3, max: Vec3) -> bool {
    let eps = 1e-4;
    let (x0, x1) = (min.x.floor() as i32, (max.x - eps).floor() as i32);
    let (y0, y1) = ((min.y.floor() as i32).max(0), ((max.y - eps).floor() as i32).min(CHUNK_SIZE_Y - 1));
    let (z0, z1) = (min.z.floor() as i32, (max.z - eps).floor() as i32);
    if y0 > y1 {
        return false;
    }

    let (mut last_cx, mut last_cz, mut cached_chunk) = (i32::MIN, i32::MIN, None);
    for x in x0..=x1 {
        for z in z0..=z1 {
            let (cx, cz, lx, lz) = World::world_to_chunk(x, z);
            if cx != last_cx || cz != last_cz {
                (last_cx, last_cz) = (cx, cz);
                cached_chunk = world.chunks.get(&(cx, cz));
            }
            if let Some(chunk) = cached_chunk {
                for y in y0..=y1 {
                    let b = chunk.get_local(lx, y, lz);
                    if matches!(b, BlockId::Door | BlockId::DoorOpen) {
                        let (dmin, dmax) =
                            door_aabb(x, y, z, b == BlockId::DoorOpen, |qx, qy, qz| {
                                world.get_block(IVec3::new(qx, qy, qz))
                            });
                        if aabb_overlaps(min, max, dmin, dmax) {
                            return true;
                        }
                        continue;
                    }
                    if b == BlockId::IronBars {
                        let (bmin, bmax) = iron_bars_aabb(x, y, z, |qx, qy, qz| {
                            world.get_block(IVec3::new(qx, qy, qz))
                        });
                        if aabb_overlaps(min, max, bmin, bmax) {
                            return true;
                        }
                        continue;
                    }
                    if !b.is_solid() {
                        continue;
                    }
                    if b.is_stairs() {
                        if stair_collides(x, y, z, chunk.get_fluid_meta(lx, y, lz), min, max) {
                            return true;
                        }
                    } else if !b.is_half_block() || min.y < y as f32 + 0.5 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Ray-AABB intersection test returning the distance parameter `t` along ray if hit.
pub fn ray_aabb_intersect(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let mut t_min = (min.x - origin.x) / if dir.x != 0.0 { dir.x } else { 1e-8 };
    let mut t_max = (max.x - origin.x) / if dir.x != 0.0 { dir.x } else { 1e-8 };
    if t_min > t_max { std::mem::swap(&mut t_min, &mut t_max); }

    let mut ty_min = (min.y - origin.y) / if dir.y != 0.0 { dir.y } else { 1e-8 };
    let mut ty_max = (max.y - origin.y) / if dir.y != 0.0 { dir.y } else { 1e-8 };
    if ty_min > ty_max { std::mem::swap(&mut ty_min, &mut ty_max); }

    if (t_min > ty_max) || (ty_min > t_max) {
        return None;
    }
    if ty_min > t_min { t_min = ty_min; }
    if ty_max < t_max { t_max = ty_max; }

    let mut tz_min = (min.z - origin.z) / if dir.z != 0.0 { dir.z } else { 1e-8 };
    let mut tz_max = (max.z - origin.z) / if dir.z != 0.0 { dir.z } else { 1e-8 };
    if tz_min > tz_max { std::mem::swap(&mut tz_min, &mut tz_max); }

    if (t_min > tz_max) || (tz_min > t_max) {
        return None;
    }
    if tz_min > t_min { t_min = tz_min; }
    if tz_max < t_max { t_max = tz_max; }

    if t_max < 0.0 {
        return None;
    }

    Some(if t_min >= 0.0 { t_min } else { t_max })
}
