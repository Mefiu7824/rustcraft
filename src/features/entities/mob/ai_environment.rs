//! Mob environmental hazards (lava, undead sunlight burning) and aquatic swimming/flopping AI.
//! Mutates `Mob` health, velocity, timers, and orientation inside `World`.

use std::f32::consts::PI;

use crate::audio::SoundId;
use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;

use super::ai::{next_rng_f32, wrap_angle_delta};
use super::constants::MOB_GRAVITY;
use super::kind::MobKind;
use super::state::{Mob, MobDamageSource};
use super::MobWorldView;

#[inline]
pub(super) fn is_sun_blocker(blk: BlockId) -> bool {
    blk.is_solid()
        || matches!(
            blk,
            BlockId::Leaves
                | BlockId::SnowLeaves
                | BlockId::CherryLeaves
                | BlockId::AutumnLeaves
        )
}

#[inline]
pub(super) fn is_column_shaded<W: MobWorldView + ?Sized>(
    world: &W,
    ix: i32,
    from_y: i32,
    iz: i32,
) -> bool {
    (from_y..=64).any(|y| is_sun_blocker(world.get_block(IVec3::new(ix, y, iz))))
}

#[inline]
pub(super) fn is_bright_light_source(blk: BlockId) -> bool {
    matches!(
        blk,
        BlockId::Torch | BlockId::Glowstone | BlockId::Lava | BlockId::FurnaceLit | BlockId::RustStoneLampLit
    )
}

pub(super) fn has_nearby_light_source<W: MobWorldView + ?Sized>(
    world: &W,
    x: i32,
    y: i32,
    z: i32,
    radius: i32,
) -> bool {
    let r_sq = radius * radius;
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            let h_sq = dx * dx + dz * dz;
            if h_sq > r_sq {
                continue;
            }
            for dy in -2..=3 {
                if h_sq + dy * dy <= r_sq
                    && is_bright_light_source(world.get_block(IVec3::new(x + dx, y + dy, z + dz)))
                {
                    return true;
                }
            }
        }
    }
    false
}

/// Returns `true` for genuinely dark spider habitat (caves, under tree canopies, overhangs,
/// or deeply shadowed night nooks away from artificial light sources). Open flat terrain
/// under open sky returns `false` even at night.
pub(super) fn is_dark_spider_spot<W: MobWorldView + ?Sized>(
    world: &W,
    x: i32,
    y: i32,
    z: i32,
) -> bool {
    if has_nearby_light_source(world, x, y, z, 5) {
        return false;
    }
    if is_column_shaded(world, x, y + 1, z) {
        return true;
    }
    if world.sunlight_factor() < 0.25 {
        let shaded_neighbors = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .filter(|&(dx, dz)| is_column_shaded(world, x + dx, y + 1, z + dz))
            .count();
        return shaded_neighbors >= 2;
    }
    false
}

impl Mob {
    #[inline]
    pub(super) fn is_in_shade<W: MobWorldView + ?Sized>(&self, world: &W) -> bool {
        let ix = self.pos.x.floor() as i32;
        let iy = (self.pos.y + self.kind.height()).ceil() as i32;
        let iz = self.pos.z.floor() as i32;
        is_column_shaded(world, ix, iy, iz)
    }

    #[inline]
    pub(super) fn is_in_dark_spot<W: MobWorldView + ?Sized>(&self, world: &W) -> bool {
        is_dark_spider_spot(
            world,
            self.pos.x.floor() as i32,
            self.pos.y.floor() as i32,
            self.pos.z.floor() as i32,
        )
    }

    fn find_nearest_standable_spot<W, P>(
        &self,
        world: &W,
        radius: i32,
        need_two_high: bool,
        mut predicate: P,
    ) -> Option<Vec3>
    where
        W: MobWorldView + ?Sized,
        P: FnMut(&W, i32, i32, i32) -> bool,
    {
        let ox = self.pos.x.floor() as i32;
        let oy = self.pos.y.floor() as i32;
        let oz = self.pos.z.floor() as i32;
        let mut best: Option<(f32, Vec3)> = None;

        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if dx == 0 && dz == 0 {
                    continue;
                }
                let horiz_sq = (dx * dx + dz * dz) as f32;
                if horiz_sq > (radius * radius) as f32 {
                    continue;
                }
                if best.is_some_and(|(best_score, _)| horiz_sq >= best_score) {
                    continue;
                }
                let (cx, cz) = (ox + dx, oz + dz);
                for dy in -2..=2 {
                    let cy = oy + dy;
                    if cy < 1 || cy > 61 {
                        continue;
                    }
                    let floor = world.get_block(IVec3::new(cx, cy - 1, cz));
                    if !floor.is_solid() || matches!(floor, BlockId::Lava | BlockId::Cactus) {
                        continue;
                    }
                    let feet = world.get_block(IVec3::new(cx, cy, cz));
                    if feet.is_solid() || feet == BlockId::Lava {
                        continue;
                    }
                    if need_two_high {
                        let head = world.get_block(IVec3::new(cx, cy + 1, cz));
                        if head.is_solid() || head == BlockId::Lava {
                            continue;
                        }
                    }
                    if !predicate(world, cx, cy, cz) {
                        continue;
                    }
                    let score = horiz_sq + (dy.abs() as f32) * 2.5;
                    if best.is_none_or(|(s, _)| score < s) {
                        best = Some((score, Vec3::new(cx as f32 + 0.5, cy as f32, cz as f32 + 0.5)));
                    }
                    break;
                }
            }
        }
        best.map(|(_, pos)| pos)
    }

    /// Searches within 10 blocks horizontally and ±2 blocks vertically for the nearest
    /// standable shaded tile (e.g. under a tree canopy or inside a nearby ground-level cave).
    /// Restricting `dy` to `-2..=2` prevents mobs from trying to reach deep underground caves.
    pub(super) fn find_nearest_shade<W: MobWorldView + ?Sized>(&self, world: &W) -> Option<Vec3> {
        self.find_nearest_standable_spot(world, 10, true, |w, cx, cy, cz| {
            is_column_shaded(w, cx, cy + 2, cz)
        })
    }

    pub(super) fn find_nearest_dark_spot<W: MobWorldView + ?Sized>(
        &self,
        world: &W,
    ) -> Option<Vec3> {
        self.find_nearest_standable_spot(world, 12, false, |w, cx, cy, cz| {
            is_dark_spider_spot(w, cx, cy, cz)
        })
    }

    /// Steers idle/unengaged spiders back toward the nearest cave, under-tree shadow, or dark spot.
    pub(super) fn update_spider_darkness_ai<W: MobWorldView + ?Sized>(
        &mut self,
        dt: f32,
        world: &W,
        pursuing: bool,
    ) -> bool {
        if self.kind != MobKind::Spider || pursuing || self.panic_timer > 0.0 {
            if self.kind == MobKind::Spider {
                self.shelter_target = None;
            }
            return false;
        }
        if self.is_in_dark_spot(world) {
            self.shelter_target = None;
            return false;
        }
        self.shelter_search_timer = (self.shelter_search_timer - dt).max(0.0);
        if self.shelter_target.is_none() || self.shelter_search_timer <= 0.0 {
            self.shelter_target = self.find_nearest_dark_spot(world);
            self.shelter_search_timer = 0.5;
        }
        if let Some(target) = self.shelter_target {
            let dx = target.x - self.pos.x;
            let dz = target.z - self.pos.z;
            self.target_yaw = dx.atan2(dz);
            self.head_yaw_offset = 0.0;
            self.ai_state_is_moving = dx * dx + dz * dz > 0.25 * 0.25;
            return true;
        }
        false
    }

    /// Steers sun-burning undead (`Zombie`, `Skeleton`) into the nearest reachable shade during
    /// bright daylight and keeps them sheltered there once covered.
    pub(super) fn update_sun_shelter_ai<W: MobWorldView + ?Sized>(
        &mut self,
        dt: f32,
        world: &W,
        in_water: bool,
    ) -> bool {
        if !matches!(self.kind, MobKind::Zombie | MobKind::Skeleton)
            || world.sunlight_factor() <= 0.65
            || in_water
        {
            if matches!(self.kind, MobKind::Zombie | MobKind::Skeleton) {
                self.shelter_target = None;
            }
            return false;
        }

        if self.is_in_shade(world) {
            self.shelter_target = None;
            self.ai_state_is_moving = false;
            return true;
        }

        self.shelter_search_timer = (self.shelter_search_timer - dt).max(0.0);
        if self.shelter_target.is_none() || self.shelter_search_timer <= 0.0 {
            self.shelter_target = self.find_nearest_shade(world);
            self.shelter_search_timer = 0.5;
        }

        if let Some(target) = self.shelter_target {
            let dx = target.x - self.pos.x;
            let dz = target.z - self.pos.z;
            self.target_yaw = dx.atan2(dz);
            self.head_yaw_offset = 0.0;
            self.ai_state_is_moving = dx * dx + dz * dz > 0.25 * 0.25;
            return true;
        }

        false
    }

    pub(super) fn apply_environment_hazards<W: MobWorldView + ?Sized>(
        &mut self,
        world: &W,
        rng: &mut u32,
    ) -> bool {
        let (min, max) = self.aabb();
        let (min_x, max_x) = (min.x.floor() as i32, max.x.floor() as i32);
        let (min_y, max_y) = (min.y.floor() as i32, max.y.floor() as i32);
        let (min_z, max_z) = (min.z.floor() as i32, max.z.floor() as i32);

        let mut in_lava = false;
        let mut in_water = false;
        for x in min_x..=max_x {
            for y in min_y..=max_y {
                for z in min_z..=max_z {
                    let b = world.get_block(IVec3::new(x, y, z));
                    if b == BlockId::Lava {
                        in_lava = true;
                    } else if matches!(b, BlockId::Water | BlockId::Kelp | BlockId::Seagrass) {
                        in_water = true;
                    }
                }
            }
        }

        if in_lava {
            self.velocity.x *= 0.8;
            self.velocity.z *= 0.8;
            if self.velocity.y < -3.0 {
                self.velocity.y = -3.0;
            }
            if self.hurt_timer <= 0.0 {
                let _ = next_rng_f32(rng);
                self.hurt(4.0, MobDamageSource::Environment);
            }
        }

        if (self.kind == MobKind::Zombie || self.kind == MobKind::Skeleton)
            && world.sunlight_factor() > 0.65
            && !in_water
            && !self.is_in_shade(world)
            && self.hurt_timer <= 0.0
        {
            self.hurt(2.0, MobDamageSource::Environment);
        }

        in_water
    }

    pub(super) fn update_aquatic_in_water<W: MobWorldView + ?Sized>(
        &mut self,
        dt: f32,
        world: &W,
        rng: &mut u32,
        player_pos: Option<Vec3>,
    ) {
        self.out_of_water_timer = 0.0;
        self.ai_timer -= dt;
        if self.ai_timer <= 0.0 {
            if next_rng_f32(rng) < 0.22 {
                self.ai_state_is_moving = false;
                self.ai_timer = 1.0 + next_rng_f32(rng) * 2.0;
            } else {
                self.ai_state_is_moving = true;
                self.target_yaw = next_rng_f32(rng) * PI * 2.0;
                self.ai_timer = 2.0 + next_rng_f32(rng) * 4.0;
            }
        }

        if let Some(target) = player_pos {
            let (dx, dy, dz) = (target.x - self.pos.x, target.y - self.pos.y, target.z - self.pos.z);
            let dist_sq = dx * dx + dy * dy + dz * dz;
            if self.kind == MobKind::Pufferfish && dist_sq < 3.2 * 3.2 {
                self.is_puffed = true;
                self.puff_timer = 2.5;
            }
            if self.kind == MobKind::Dolphin && dist_sq < 14.0 * 14.0 && dist_sq > 2.5 * 2.5 {
                self.target_yaw = dx.atan2(dz) + (next_rng_f32(rng) - 0.5) * 0.4;
                self.ai_state_is_moving = true;
            }
        }

        if self.puff_timer > 0.0 {
            self.puff_timer -= dt;
            if self.puff_timer <= 0.0 {
                self.is_puffed = false;
            }
        }

        if self.kind == MobKind::Dolphin {
            self.jump_timer -= dt;
            let above_pos = (self.pos + Vec3::new(0.0, 1.2, 0.0)).floor_to_ivec();
            if self.jump_timer <= 0.0
                && world.get_block(above_pos) == BlockId::Air
                && self.ai_state_is_moving
            {
                self.jump_timer = 4.5 + next_rng_f32(rng) * 5.0;
                self.velocity.y = 5.2;
                self.pending_sound = Some(SoundId::DolphinJump);
            }
        }

        self.yaw += wrap_angle_delta(self.target_yaw - self.yaw) * (4.5 * dt).min(1.0);

        let swim_speed = match self.kind {
            MobKind::Dolphin => if self.ai_state_is_moving { 4.2 } else { 1.5 },
            MobKind::Salmon => if self.ai_state_is_moving { 2.4 } else { 0.9 },
            _ => if self.ai_state_is_moving { 1.8 } else { 0.6 },
        };
        let forward = Vec3::new(self.yaw.sin(), 0.0, self.yaw.cos());
        let surface_above = world.get_block((self.pos + Vec3::new(0.0, 0.6, 0.0)).floor_to_ivec());
        let floor_below = world.get_block((self.pos - Vec3::new(0.0, 0.4, 0.0)).floor_to_ivec());
        let target_vy = if floor_below.is_solid() {
            1.2
        } else if surface_above == BlockId::Air && self.velocity.y <= 0.5 {
            -0.8
        } else {
            (self.id.wrapping_mul(101) % 5) as f32 * 0.3 - 0.6
        };

        self.velocity.x += (forward.x * swim_speed - self.velocity.x) * (6.0 * dt).min(1.0);
        self.velocity.z += (forward.z * swim_speed - self.velocity.z) * (6.0 * dt).min(1.0);
        if self.velocity.y < 3.0 {
            self.velocity.y += (target_vy - self.velocity.y) * (4.0 * dt).min(1.0);
        } else {
            self.velocity.y -= 18.0 * dt;
        }

        let current_pitch = (-self.velocity.y * 0.22).clamp(-0.55, 0.55);
        self.swim_pitch += (current_pitch - self.swim_pitch) * (6.0 * dt).min(1.0);

        let _ = self.apply_movement(dt, world);
        self.walk_phase += dt * (self.velocity.x.hypot(self.velocity.z) * 5.0 + 3.0);
    }

    pub(super) fn update_aquatic_on_land<W: MobWorldView + ?Sized>(
        &mut self,
        dt: f32,
        world: &W,
        rng: &mut u32,
    ) {
        self.out_of_water_timer += dt;
        self.velocity.y -= MOB_GRAVITY * dt;
        self.velocity.x *= (1.0 - 5.0 * dt).max(0.0);
        self.velocity.z *= (1.0 - 5.0 * dt).max(0.0);

        self.walk_phase += dt * 16.0;
        if self.on_ground {
            self.ai_timer -= dt;
            if self.ai_timer <= 0.0 {
                self.ai_timer = 0.5 + next_rng_f32(rng) * 0.8;
                self.velocity.y = 3.0 + next_rng_f32(rng) * 1.5;
                self.velocity.x = (next_rng_f32(rng) - 0.5) * 2.8;
                self.velocity.z = (next_rng_f32(rng) - 0.5) * 2.8;
                self.on_ground = false;
                self.pending_sound = Some(SoundId::FishFlop);
            }
        }

        if self.out_of_water_timer >= 12.0 && self.hurt_timer <= 0.0 {
            self.hurt(2.0, MobDamageSource::Environment);
        }
        let _ = self.apply_movement(dt, world);
    }
}
