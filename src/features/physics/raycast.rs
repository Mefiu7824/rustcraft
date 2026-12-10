//! 3D DDA voxel traversal (`traverse_voxels`), block interaction raycasting, and camera pullback.
//! Shared between player block targeting, third-person camera collision, and audio occlusion.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::{door_aabb, iron_bars_aabb, BlockId};
use crate::features::world::World;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RaycastHit {
    pub block_pos: IVec3,
    pub normal: IVec3,
    pub distance: f32,
}

/// Ray-AABB intersection returning `(t, outward_face_normal)` for front-facing entry (`t >= 0`).
pub fn ray_aabb_intersect_with_normal(
    origin: Vec3,
    dir: Vec3,
    min: Vec3,
    max: Vec3,
) -> Option<(f32, IVec3)> {
    let slab = |o: f32, d: f32, bmin: f32, bmax: f32| -> Option<(f32, f32, i32)> {
        if d.abs() < 1e-8 {
            if o < bmin || o > bmax {
                None
            } else {
                Some((-f32::INFINITY, f32::INFINITY, 0))
            }
        } else {
            let inv = 1.0 / d;
            let t0 = (bmin - o) * inv;
            let t1 = (bmax - o) * inv;
            if t0 <= t1 {
                Some((t0, t1, -1))
            } else {
                Some((t1, t0, 1))
            }
        }
    };

    let (tx0, tx1, nx) = slab(origin.x, dir.x, min.x, max.x)?;
    let (ty0, ty1, ny) = slab(origin.y, dir.y, min.y, max.y)?;
    let (tz0, tz1, nz) = slab(origin.z, dir.z, min.z, max.z)?;

    let mut t_enter = tx0;
    let mut normal = IVec3::new(nx, 0, 0);
    if ty0 > t_enter {
        t_enter = ty0;
        normal = IVec3::new(0, ny, 0);
    }
    if tz0 > t_enter {
        t_enter = tz0;
        normal = IVec3::new(0, 0, nz);
    }
    let t_exit = tx1.min(ty1).min(tz1);
    if t_exit < 0.0 || t_enter > t_exit || t_enter < 0.0 {
        return None;
    }
    Some((t_enter, normal))
}

pub(crate) fn traverse_voxels<T>(
    origin: Vec3,
    dir: Vec3,
    max_dist: f32,
    mut visitor: impl FnMut(IVec3, IVec3, f32) -> Option<T>,
) -> Option<T> {
    let mut x = origin.x.floor() as i32;
    let mut y = origin.y.floor() as i32;
    let mut z = origin.z.floor() as i32;

    let step_x = if dir.x > 0.0 { 1 } else { -1 };
    let step_y = if dir.y > 0.0 { 1 } else { -1 };
    let step_z = if dir.z > 0.0 { 1 } else { -1 };

    let t_delta_x = if dir.x.abs() > 1e-8 { 1.0 / dir.x.abs() } else { f32::INFINITY };
    let t_delta_y = if dir.y.abs() > 1e-8 { 1.0 / dir.y.abs() } else { f32::INFINITY };
    let t_delta_z = if dir.z.abs() > 1e-8 { 1.0 / dir.z.abs() } else { f32::INFINITY };

    let next_b = |p: f32, s: i32| if s > 0 { p.floor() + 1.0 - p } else { p - p.floor() };
    let mut t_max_x = if dir.x.abs() > 1e-8 { next_b(origin.x, step_x) * t_delta_x } else { f32::INFINITY };
    let mut t_max_y = if dir.y.abs() > 1e-8 { next_b(origin.y, step_y) * t_delta_y } else { f32::INFINITY };
    let mut t_max_z = if dir.z.abs() > 1e-8 { next_b(origin.z, step_z) * t_delta_z } else { f32::INFINITY };

    let mut last_normal = IVec3::new(0, 0, 0);
    let mut traveled = 0.0f32;

    while traveled <= max_dist {
        if let Some(res) = visitor(IVec3::new(x, y, z), last_normal, traveled) {
            return Some(res);
        }
        if t_max_x < t_max_y && t_max_x < t_max_z {
            x += step_x;
            traveled = t_max_x;
            t_max_x += t_delta_x;
            last_normal = IVec3::new(-step_x, 0, 0);
        } else if t_max_y < t_max_z {
            y += step_y;
            traveled = t_max_y;
            t_max_y += t_delta_y;
            last_normal = IVec3::new(0, -step_y, 0);
        } else {
            z += step_z;
            traveled = t_max_z;
            t_max_z += t_delta_z;
            last_normal = IVec3::new(0, 0, -step_z);
        }
    }
    None
}

/// Casts a DDA ray through `world` returning the first targetable voxel within `max_dist`.
pub fn raycast_world(world: &World, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<RaycastHit> {
    let dir = dir.normalized();
    if dir.length_sq() < 1e-8 {
        return None;
    }
    traverse_voxels(origin, dir, max_dist, |pos, normal, distance| {
        let b = world.get_block(pos);
        if matches!(b, BlockId::Door | BlockId::DoorOpen) {
            let (dmin, dmax) = door_aabb(pos.x, pos.y, pos.z, b == BlockId::DoorOpen, |qx, qy, qz| {
                world.get_block(IVec3::new(qx, qy, qz))
            });
            return ray_aabb_intersect_with_normal(origin, dir, dmin, dmax)
                .filter(|&(t, _)| t <= max_dist)
                .map(|(t, n)| RaycastHit {
                    block_pos: pos,
                    normal: n,
                    distance: t,
                });
        }
        if b == BlockId::IronBars {
            let (bmin, bmax) = iron_bars_aabb(pos.x, pos.y, pos.z, |qx, qy, qz| {
                world.get_block(IVec3::new(qx, qy, qz))
            });
            return ray_aabb_intersect_with_normal(origin, dir, bmin, bmax)
                .filter(|&(t, _)| t <= max_dist)
                .map(|(t, n)| RaycastHit {
                    block_pos: pos,
                    normal: n,
                    distance: t,
                });
        }
        b.is_targetable()
            .then_some(RaycastHit { block_pos: pos, normal, distance })
    })
}

/// Returns the clamped camera distance pulled in front of solid blocks.
pub fn raycast_camera_collision(world: &World, origin: Vec3, dir: Vec3, max_dist: f32) -> f32 {
    let dir = dir.normalized();
    if dir.length_sq() < 1e-8 {
        return max_dist;
    }
    traverse_voxels(origin, dir, max_dist, |pos, _, traveled| {
        let b = world.get_block(pos);
        if matches!(b, BlockId::Door | BlockId::DoorOpen) {
            let (dmin, dmax) = door_aabb(pos.x, pos.y, pos.z, b == BlockId::DoorOpen, |qx, qy, qz| {
                world.get_block(IVec3::new(qx, qy, qz))
            });
            return ray_aabb_intersect_with_normal(origin, dir, dmin, dmax)
                .filter(|&(t, _)| t <= max_dist)
                .map(|(t, _)| (t - 0.25).max(0.25));
        }
        if b == BlockId::IronBars {
            let (bmin, bmax) = iron_bars_aabb(pos.x, pos.y, pos.z, |qx, qy, qz| {
                world.get_block(IVec3::new(qx, qy, qz))
            });
            return ray_aabb_intersect_with_normal(origin, dir, bmin, bmax)
                .filter(|&(t, _)| t <= max_dist)
                .map(|(t, _)| (t - 0.25).max(0.25));
        }
        b.is_solid().then(|| (traveled - 0.25).max(0.25))
    })
    .unwrap_or(max_dist)
}
