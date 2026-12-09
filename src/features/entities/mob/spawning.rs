//! Natural hostile (night surface / cave), passive herd (daytime grass), and aquatic mob spawning rules.
//! Evaluates loaded world blocks around a player center and spawns mobs into `MobManager`.

use std::f32::consts::PI;

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::world::CHUNK_SIZE_Y;

use super::ai_environment::is_dark_spider_spot;
use super::MobWorldView;

use super::constants::{
    DESPAWN_DISTANCE_SQ, MAX_AQUATIC_NEARBY, MAX_HOSTILE_NEARBY, MAX_PASSIVE_NEARBY,
};
use super::kind::MobKind;
use super::manager::MobManager;

#[inline]
fn next_rng_f32(state: &mut u32) -> f32 {
    *state = state.wrapping_mul(1664525).wrapping_add(1013904223);
    (*state as f32) / (u32::MAX as f32)
}

#[inline]
fn pick_open_surface_hostile_kind(roll: f32) -> MobKind {
    if roll < 0.44 {
        MobKind::Zombie
    } else if roll < 0.75 {
        MobKind::Skeleton
    } else {
        MobKind::Reaper
    }
}

#[inline]
fn pick_cave_hostile_kind(roll: f32) -> MobKind {
    if roll < 0.28 {
        MobKind::Zombie
    } else if roll < 0.50 {
        MobKind::Skeleton
    } else if roll < 0.68 {
        MobKind::Reaper
    } else {
        MobKind::Spider
    }
}

#[inline]
fn pick_aquatic_kind(roll: f32) -> MobKind {
    if roll < 0.35 {
        MobKind::Cod
    } else if roll < 0.60 {
        MobKind::Salmon
    } else if roll < 0.75 {
        MobKind::TropicalFish
    } else if roll < 0.88 {
        MobKind::Pufferfish
    } else {
        MobKind::Dolphin
    }
}

#[inline]
fn pick_passive_kind(roll: f32) -> MobKind {
    if roll < 0.28 {
        MobKind::Pig
    } else if roll < 0.54 {
        MobKind::Cow
    } else if roll < 0.80 {
        MobKind::Sheep
    } else {
        MobKind::Chicken
    }
}

impl MobManager {
    pub(super) fn try_natural_spawn<W: MobWorldView + ?Sized>(
        &mut self,
        world: &W,
        player_pos: Vec3,
        rng: &mut u32,
    ) {
        let is_night = world.sunlight_factor() < 0.50;
        let hostile_count = self
            .mobs
            .iter()
            .filter(|m| {
                let (dx, dz) = (m.pos.x - player_pos.x, m.pos.z - player_pos.z);
                m.kind.is_hostile() && !m.is_dead && dx * dx + dz * dz <= DESPAWN_DISTANCE_SQ
            })
            .count();

        if hostile_count >= MAX_HOSTILE_NEARBY {
            return;
        }
        if !is_night && next_rng_f32(rng) > 0.40 {
            return;
        }

        let attempts = if is_night { 5 } else { 2 };
        for _ in 0..attempts {
            let angle = next_rng_f32(rng) * PI * 2.0;
            let dist = 14.0 + next_rng_f32(rng) * 24.0;
            let target_x = (player_pos.x + angle.cos() * dist).floor() as i32;
            let target_z = (player_pos.z + angle.sin() * dist).floor() as i32;

            if is_night {
                if let Some(sy) = find_night_surface_y(world, target_x, target_z) {
                    let dark_spot = is_dark_spider_spot(world, target_x, sy, target_z);
                    let roll = next_rng_f32(rng);
                    let kind = if dark_spot {
                        pick_cave_hostile_kind(roll)
                    } else {
                        pick_open_surface_hostile_kind(roll)
                    };
                    let spawn_pos = Vec3::new(target_x as f32 + 0.5, sy as f32, target_z as f32 + 0.5);
                    self.spawn_mob(kind, spawn_pos);
                    crate::log_info!(
                        "MOB",
                        "Night surface spawn: {:?} at ({:.1}, {:.1}, {:.1})",
                        kind,
                        spawn_pos.x,
                        spawn_pos.y,
                        spawn_pos.z
                    );
                    return;
                }
            }

            if let Some(cy) = find_cave_spawn_y(world, target_x, target_z, player_pos.y.floor() as i32) {
                let roll = next_rng_f32(rng);
                let dark_spot = is_dark_spider_spot(world, target_x, cy, target_z);
                let kind = if dark_spot {
                    pick_cave_hostile_kind(roll)
                } else {
                    pick_open_surface_hostile_kind(roll)
                };
                let spawn_pos = Vec3::new(target_x as f32 + 0.5, cy as f32, target_z as f32 + 0.5);
                self.spawn_mob(kind, spawn_pos);
                return;
            }

            if let Some(ty) = find_under_tree_spawn_y(world, target_x, target_z) {
                if is_night || next_rng_f32(rng) < 0.35 {
                    let spawn_pos =
                        Vec3::new(target_x as f32 + 0.5, ty as f32, target_z as f32 + 0.5);
                    self.spawn_mob(MobKind::Spider, spawn_pos);
                    return;
                }
            }

            if let Some((bot, top)) = find_water_column(world, target_x, target_z) {
                let aquatic_count = self
                    .mobs
                    .iter()
                    .filter(|mob| {
                        let (dx, dz) = (mob.pos.x - player_pos.x, mob.pos.z - player_pos.z);
                        mob.kind.is_aquatic() && !mob.is_dead && dx * dx + dz * dz <= DESPAWN_DISTANCE_SQ
                    })
                    .count();
                if aquatic_count < MAX_AQUATIC_NEARBY {
                    let spawn_y = bot as f32 + 0.5 + next_rng_f32(rng) * ((top - bot) as f32 - 0.5);
                    let kind = pick_aquatic_kind(next_rng_f32(rng));
                    let spawn_pos = Vec3::new(target_x as f32 + 0.5, spawn_y, target_z as f32 + 0.5);
                    self.spawn_mob(kind, spawn_pos);
                    crate::log_info!(
                        "MOB",
                        "Aquatic spawn: {:?} at ({:.1}, {:.1}, {:.1})",
                        kind,
                        spawn_pos.x,
                        spawn_pos.y,
                        spawn_pos.z
                    );
                    return;
                }
            }
        }
    }

    /// Spawns natural daytime passive animal herds (Pig, Cow, Sheep, Chicken) on open grassy terrain.
    pub(super) fn try_passive_spawn<W: MobWorldView + ?Sized>(
        &mut self,
        world: &W,
        player_pos: Vec3,
        rng: &mut u32,
    ) {
        if !world.is_daytime() {
            return;
        }
        let passive_count = self
            .mobs
            .iter()
            .filter(|m| {
                let (dx, dz) = (m.pos.x - player_pos.x, m.pos.z - player_pos.z);
                matches!(
                    m.kind,
                    MobKind::Pig | MobKind::Cow | MobKind::Sheep | MobKind::Chicken
                ) && !m.is_dead
                    && dx * dx + dz * dz <= DESPAWN_DISTANCE_SQ
            })
            .count();
        if passive_count >= MAX_PASSIVE_NEARBY {
            return;
        }

        let remaining = MAX_PASSIVE_NEARBY - passive_count;
        let mut fallback: Option<(i32, i32, i32)> = None;
        let mut chosen: Option<(i32, i32, i32, bool)> = None;
        for _ in 0..8 {
            let angle = next_rng_f32(rng) * PI * 2.0;
            let dist = 16.0 + next_rng_f32(rng) * 26.0;
            let base_x = (player_pos.x + angle.cos() * dist).floor() as i32;
            let base_z = (player_pos.z + angle.sin() * dist).floor() as i32;
            let Some(sy) = find_passive_surface_y(world, base_x, base_z) else {
                continue;
            };

            if is_near_water(world, base_x, sy, base_z) {
                chosen = Some((base_x, sy, base_z, true));
                break;
            }
            if fallback.is_none() {
                fallback = Some((base_x, sy, base_z));
            }
        }

        let Some((base_x, sy, base_z, near_water)) =
            chosen.or_else(|| fallback.map(|(x, y, z)| (x, y, z, false)))
        else {
            return;
        };

        let kind = pick_passive_kind(next_rng_f32(rng));
        let bonus = usize::from(near_water);
        let desired_herd = (2 + bonus + (next_rng_f32(rng) * 2.0) as usize).min(remaining);
        let mut spawned = 0usize;
        for i in 0..desired_herd {
            let (sx, sz) = if i == 0 {
                (base_x, base_z)
            } else {
                let ox = (next_rng_f32(rng) * 7.0) as i32 - 3;
                let oz = (next_rng_f32(rng) * 7.0) as i32 - 3;
                (base_x + ox, base_z + oz)
            };
            if let Some(hy) = find_passive_surface_y(world, sx, sz) {
                let spawn_pos = Vec3::new(sx as f32 + 0.5, hy as f32, sz as f32 + 0.5);
                self.spawn_mob(kind, spawn_pos);
                spawned += 1;
            }
        }
        if spawned > 0 {
            crate::log_info!(
                "MOB",
                "Natural passive herd spawn: {}x {:?} near ({}, {}, {}){}",
                spawned,
                kind,
                base_x,
                sy,
                base_z,
                if near_water { " [watering hole]" } else { "" }
            );
        }
    }
}

/// Checks whether a passive spawn candidate is within 6 blocks of natural surface water
/// (such as a watering hole, pond, or riverbank).
pub(super) fn is_near_water<W: MobWorldView + ?Sized>(world: &W, x: i32, y: i32, z: i32) -> bool {
    for dx in (-6..=6).step_by(2) {
        for dz in (-6..=6).step_by(2) {
            if dx == 0 && dz == 0 {
                continue;
            }
            for dy in -2..=0 {
                if world.get_block(IVec3::new(x + dx, y + dy, z + dz)) == BlockId::Water {
                    return true;
                }
            }
        }
    }
    false
}

fn find_passive_surface_y<W: MobWorldView + ?Sized>(world: &W, x: i32, z: i32) -> Option<i32> {
    for y in (20..(CHUNK_SIZE_Y - 2)).rev() {
        let block = world.get_block(IVec3::new(x, y, z));
        if !block.is_solid() {
            continue;
        }
        if matches!(block, BlockId::Grass | BlockId::Snow) {
            let above1 = world.get_block(IVec3::new(x, y + 1, z));
            let above2 = world.get_block(IVec3::new(x, y + 2, z));
            if !above1.is_solid()
                && !matches!(above1, BlockId::Water | BlockId::Lava)
                && above2 == BlockId::Air
            {
                return Some(y + 1);
            }
        }
        // First solid surface block wasn't valid open grass (e.g. tree canopy, stone, sand, roof).
        return None;
    }
    None
}

fn find_night_surface_y<W: MobWorldView + ?Sized>(world: &W, x: i32, z: i32) -> Option<i32> {
    for y in (1..(CHUNK_SIZE_Y - 1)).rev() {
        let block = world.get_block(IVec3::new(x, y, z));
        if block.is_solid()
            && !block.is_leaves()
            && !matches!(block, BlockId::Lava | BlockId::Water)
        {
            let above1 = world.get_block(IVec3::new(x, y + 1, z));
            let above2 = world.get_block(IVec3::new(x, y + 2, z));
            if above1 == BlockId::Air && above2 == BlockId::Air {
                return Some(y + 1);
            }
        }
    }
    None
}

fn find_under_tree_spawn_y<W: MobWorldView + ?Sized>(world: &W, x: i32, z: i32) -> Option<i32> {
    let mut saw_canopy = false;
    for y in (1..(CHUNK_SIZE_Y - 1)).rev() {
        let block = world.get_block(IVec3::new(x, y, z));
        if block.is_leaves() {
            saw_canopy = true;
            continue;
        }
        if !saw_canopy {
            if block.is_solid() {
                return None;
            }
            continue;
        }
        if block.is_solid() && !matches!(block, BlockId::Lava | BlockId::Water) {
            let above1 = world.get_block(IVec3::new(x, y + 1, z));
            if above1 == BlockId::Air && is_dark_spider_spot(world, x, y + 1, z) {
                return Some(y + 1);
            }
            return None;
        }
    }
    None
}

fn find_cave_spawn_y<W: MobWorldView + ?Sized>(
    world: &W,
    x: i32,
    z: i32,
    player_y: i32,
) -> Option<i32> {
    let y_min = (player_y - 12).clamp(2, CHUNK_SIZE_Y - 6);
    let y_max = (player_y + 8).clamp(3, CHUNK_SIZE_Y - 4);
    for y in y_min..=y_max {
        let floor_block = world.get_block(IVec3::new(x, y, z));
        if floor_block.is_solid() && floor_block != BlockId::Lava && floor_block != BlockId::Water {
            let above1 = world.get_block(IVec3::new(x, y + 1, z));
            let above2 = world.get_block(IVec3::new(x, y + 2, z));
            if above1 == BlockId::Air && above2 == BlockId::Air {
                if ((y + 3)..CHUNK_SIZE_Y).any(|cy| world.get_block(IVec3::new(x, cy, z)).is_solid()) {
                    return Some(y + 1);
                }
            }
        }
    }
    None
}

fn find_water_column<W: MobWorldView + ?Sized>(world: &W, x: i32, z: i32) -> Option<(i32, i32)> {
    for y in (2..=21).rev() {
        if world.get_block(IVec3::new(x, y, z)) == BlockId::Water {
            let mut bot_y = y;
            for by in (1..y).rev() {
                let b = world.get_block(IVec3::new(x, by, z));
                if !matches!(b, BlockId::Water | BlockId::Kelp | BlockId::Seagrass) {
                    bot_y = by + 1;
                    break;
                }
            }
            if y - bot_y >= 2 {
                return Some((bot_y, y));
            }
            return None;
        }
    }
    None
}
