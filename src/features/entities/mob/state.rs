//! Core `Mob` struct, constructor, AABB queries, damage/knockback, and stepped voxel movement.
//! Mutates `Mob` physical state and triggers `World::box_collides` checks.

use std::f32::consts::PI;

use crate::audio::SoundId;
use crate::core::math::{IVec3, Vec3};
use crate::features::net::protocol::{
    MOB_FLAG_HUMANOID_NPC, MOB_FLAG_INVULNERABLE, MOB_FLAG_NAME_VISIBLE, MOB_FLAG_NO_AI,
    MOB_FLAG_PERSISTENT, MOB_FLAG_SILENT,
};
use crate::features::player::trading::{TradeOffer, VillagerProfession};

use super::kind::MobKind;
use super::MobWorldView;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MobDamageSource {
    /// Entity-sourced attack (melee, arrow, explosion/lightning) that applies directional knockback.
    Attack { knockback_dir: Vec3 },
    /// Environmental hazard (sunlight, lava, suffocation, fire, drowning, fall) with no knockback.
    Environment,
}

#[derive(Clone, Debug)]
pub struct Mob {
    pub id: u32,
    pub kind: MobKind,
    pub pos: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    pub head_yaw_offset: f32,
    pub health: f32,
    pub hurt_timer: f32,
    pub death_timer: f32,
    pub is_dead: bool,
    pub walk_phase: f32,
    pub on_ground: bool,
    pub in_water: bool,
    pub ai_timer: f32,
    pub ai_state_is_moving: bool,
    pub target_yaw: f32,
    pub panic_timer: f32,
    pub despawn_pending: bool,
    pub ambient_sound_timer: f32,
    pub pending_sound: Option<SoundId>,
    pub fuse: f32,
    pub is_ignited: bool,
    pub in_love: f32,
    pub breed_cooldown: f32,
    pub is_baby: bool,
    pub age: f32,
    pub love_particle_timer: f32,
    pub wool_color: u8,
    pub is_sheared: bool,
    pub eat_grass_timer: f32,
    pub is_puffed: bool,
    pub puff_timer: f32,
    pub swim_pitch: f32,
    pub jump_timer: f32,
    pub out_of_water_timer: f32,
    pub fish_variant: u8,
    pub villager_profession: u8,
    pub trades: Vec<TradeOffer>,
    pub attack_cooldown: f32,
    pub home_pos: Option<Vec3>,
    pub shelter_target: Option<Vec3>,
    pub shelter_door: Option<IVec3>,
    pub shelter_search_timer: f32,
    pub opened_door: Option<IVec3>,
    pub door_close_timer: f32,
    pub player_anger_timer: f32,
    pub patrol_angle: f32,
    pub hostile_target_pos: Option<Vec3>,
    pub network_start_pos: Option<Vec3>,
    pub network_target_pos: Option<Vec3>,
    pub network_interp_elapsed: f32,
    pub network_start_yaw: f32,
    pub network_target_yaw: f32,
    pub network_start_walk_phase: f32,
    pub network_target_walk_phase: f32,
    pub custom_name: Option<String>,
    pub npc_flags: u8,
    pub max_health: f32,
    pub tags: Vec<String>,
    pub owner_id: u32,
    pub skin_hash: Option<[u8; 32]>,
}

impl Mob {
    pub fn new(id: u32, kind: MobKind, pos: Vec3) -> Self {
        let max_hp = kind.max_health();
        let initial_ambient = 3.0 + ((id.wrapping_mul(2654435761) % 1000) as f32 / 1000.0) * 8.0;
        let wool_color = if kind == MobKind::Sheep {
            let roll = (id.wrapping_mul(1664525) % 100) as u8;
            if roll < 80 {
                0
            } else if roll < 85 {
                8
            } else if roll < 90 {
                7
            } else if roll < 95 {
                15
            } else if roll < 98 {
                12
            } else {
                6
            }
        } else {
            0
        };
        let villager_profession = if kind == MobKind::Villager {
            (id % 5) as u8
        } else {
            0
        };
        let trades = if kind == MobKind::Villager {
            VillagerProfession::from_u8(villager_profession).default_trades()
        } else {
            Vec::new()
        };
        Mob {
            id,
            kind,
            pos,
            velocity: Vec3::zero(),
            yaw: 0.0,
            head_yaw_offset: 0.0,
            health: max_hp,
            hurt_timer: 0.0,
            death_timer: 0.0,
            is_dead: false,
            walk_phase: 0.0,
            on_ground: false,
            in_water: false,
            ai_timer: 1.0,
            ai_state_is_moving: false,
            target_yaw: 0.0,
            panic_timer: 0.0,
            despawn_pending: false,
            ambient_sound_timer: initial_ambient,
            pending_sound: None,
            fuse: 0.0,
            is_ignited: false,
            in_love: 0.0,
            breed_cooldown: 0.0,
            is_baby: false,
            age: 0.0,
            love_particle_timer: 0.0,
            wool_color,
            is_sheared: false,
            eat_grass_timer: 0.0,
            is_puffed: false,
            puff_timer: 0.0,
            swim_pitch: 0.0,
            jump_timer: 3.0 + ((id % 7) as f32),
            out_of_water_timer: 0.0,
            fish_variant: (id % 4) as u8,
            villager_profession,
            trades,
            attack_cooldown: 0.0,
            home_pos: matches!(
                kind,
                MobKind::Villager | MobKind::IronGolem | MobKind::FallenGuardian
            )
            .then_some(pos),
            shelter_target: None,
            shelter_door: None,
            shelter_search_timer: 0.0,
            opened_door: None,
            door_close_timer: 0.0,
            player_anger_timer: 0.0,
            patrol_angle: (id as f32) * 1.37,
            hostile_target_pos: None,
            network_start_pos: None,
            network_target_pos: None,
            network_interp_elapsed: 0.0,
            network_start_yaw: 0.0,
            network_target_yaw: 0.0,
            network_start_walk_phase: 0.0,
            network_target_walk_phase: 0.0,
            custom_name: None,
            npc_flags: 0,
            max_health: max_hp,
            tags: Vec::new(),
            owner_id: 0,
            skin_hash: None,
        }
    }

    #[inline]
    pub fn has_flag(&self, flag: u8) -> bool {
        (self.npc_flags & flag) != 0
    }

    #[inline]
    pub fn set_npc_flag(&mut self, flag: u8, enabled: bool) {
        if enabled {
            self.npc_flags |= flag;
        } else {
            self.npc_flags &= !flag;
        }
    }

    #[inline]
    pub fn has_no_ai(&self) -> bool {
        self.has_flag(MOB_FLAG_NO_AI)
    }

    #[inline]
    pub fn is_invulnerable(&self) -> bool {
        self.has_flag(MOB_FLAG_INVULNERABLE)
    }

    #[inline]
    pub fn is_name_visible(&self) -> bool {
        self.has_flag(MOB_FLAG_NAME_VISIBLE)
    }

    #[inline]
    pub fn is_silent(&self) -> bool {
        self.has_flag(MOB_FLAG_SILENT)
    }

    #[inline]
    pub fn is_persistent(&self) -> bool {
        self.has_flag(MOB_FLAG_PERSISTENT)
    }

    #[inline]
    pub fn is_humanoid_npc(&self) -> bool {
        self.has_flag(MOB_FLAG_HUMANOID_NPC)
    }

    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t == tag)
    }

    pub fn add_tag(&mut self, tag: impl Into<String>) {
        let tag = tag.into();
        if !tag.is_empty() && self.tags.len() < 32 && !self.has_tag(&tag) {
            self.tags.push(tag);
        }
    }

    pub fn remove_tag(&mut self, tag: &str) -> bool {
        let before = self.tags.len();
        self.tags.retain(|t| t != tag);
        self.tags.len() != before
    }

    pub fn aabb(&self) -> (Vec3, Vec3) {
        let scale = if self.is_baby { 0.5 } else { 1.0 };
        let (hw, h) = if self.kind == MobKind::Pufferfish && self.is_puffed {
            (0.46 * scale, 0.65 * scale)
        } else {
            (self.kind.half_width() * scale, self.kind.height() * scale)
        };
        (
            Vec3::new(self.pos.x - hw, self.pos.y, self.pos.z - hw),
            Vec3::new(self.pos.x + hw, self.pos.y + h, self.pos.z + hw),
        )
    }

    pub fn intersects_block(&self, block_pos: IVec3) -> bool {
        let (min, max) = self.aabb();
        min.x < block_pos.x as f32 + 1.0
            && max.x > block_pos.x as f32
            && min.y < block_pos.y as f32 + 1.0
            && max.y > block_pos.y as f32
            && min.z < block_pos.z as f32 + 1.0
            && max.z > block_pos.z as f32
    }

    /// Center of mass / torso for particle effects and targeting.
    pub fn center_pos(&self) -> Vec3 {
        Vec3::new(
            self.pos.x,
            self.pos.y + self.kind.height() * 0.5,
            self.pos.z,
        )
    }

    pub(super) fn navigation_yaw<W: MobWorldView + ?Sized>(
        &self,
        world: &W,
        desired_yaw: f32,
    ) -> Option<f32> {
        use crate::features::blocks::BlockId;

        let scale = if self.is_baby { 0.5 } else { 1.0 };
        let half_width = self.kind.half_width() * scale;
        let height = self.kind.height() * scale;
        let look_ahead = (half_width + 0.55).max(0.9);
        let offsets = [0.0, 0.55, -0.55, 1.1, -1.1, 1.65, -1.65, 2.2, -2.2, PI];
        let inset = 0.05_f32.min(half_width * 0.4);
        let support_y = (self.pos.y - 0.1).floor() as i32;
        let foot_y = self.pos.y.floor() as i32;
        let mut best: Option<(f32, f32)> = None;

        for offset in offsets {
            let yaw = desired_yaw + offset;
            let next_x = self.pos.x + yaw.sin() * look_ahead;
            let next_z = self.pos.z + yaw.cos() * look_ahead;
            let support = [
                (next_x - half_width + inset, next_z - half_width + inset),
                (next_x + half_width - inset, next_z - half_width + inset),
                (next_x - half_width + inset, next_z + half_width - inset),
                (next_x + half_width - inset, next_z + half_width - inset),
            ];
            let min = Vec3::new(next_x - half_width, self.pos.y, next_z - half_width);
            let max = Vec3::new(
                next_x + half_width,
                self.pos.y + height,
                next_z + half_width,
            );

            let vertical_penalty = if world.box_collides(min, max) {
                // Villagers can pass through closed or open wooden doors along their doorway.
                let door_ahead = self.kind == MobKind::Villager
                    && matches!(
                        world.get_block(IVec3::new(
                            next_x.floor() as i32,
                            foot_y,
                            next_z.floor() as i32,
                        )),
                        BlockId::Door | BlockId::DoorOpen
                    );
                if door_ahead {
                    0.0
                } else {
                    // Check walkable 1-block step-up matching `apply_movement`'s `step_height = 1.05`.
                    let cur_head_min = Vec3::new(
                        self.pos.x - half_width,
                        self.pos.y + 1.05,
                        self.pos.z - half_width,
                    );
                    let cur_head_max = Vec3::new(
                        self.pos.x + half_width,
                        self.pos.y + 1.05 + height,
                        self.pos.z + half_width,
                    );
                    let step_min =
                        Vec3::new(next_x - half_width, self.pos.y + 1.05, next_z - half_width);
                    let step_max = Vec3::new(
                        next_x + half_width,
                        self.pos.y + 1.05 + height,
                        next_z + half_width,
                    );
                    let step_hazard = support.iter().any(|&(x, z)| {
                        matches!(
                            world.get_block(IVec3::new(
                                x.floor() as i32,
                                support_y + 2,
                                z.floor() as i32,
                            )),
                            BlockId::Lava | BlockId::Cactus
                        )
                    });
                    let step_support_ok = !step_hazard
                        && support.iter().any(|&(x, z)| {
                            let b = world.get_block(IVec3::new(
                                x.floor() as i32,
                                support_y + 1,
                                z.floor() as i32,
                            ));
                            b.is_solid() && !matches!(b, BlockId::Lava | BlockId::Cactus)
                        });
                    if !step_support_ok
                        || world.box_collides(cur_head_min, cur_head_max)
                        || world.box_collides(step_min, step_max)
                    {
                        continue;
                    }
                    0.08
                }
            } else {
                // Allow flat ground (dy = 0) and safe 1..=2 block step-downs while rejecting tall cliffs/lava.
                let mut found_drop: Option<i32> = None;
                for dy_drop in 0..=2 {
                    let sy = support_y - dy_drop;
                    if sy < 0 {
                        break;
                    }
                    let air_hazard = support.iter().any(|&(x, z)| {
                        matches!(
                            world.get_block(IVec3::new(
                                x.floor() as i32,
                                sy + 1,
                                z.floor() as i32,
                            )),
                            BlockId::Lava | BlockId::Cactus
                        )
                    });
                    let floor_hazard = support.iter().any(|&(x, z)| {
                        let (ix, iz) = (x.floor() as i32, z.floor() as i32);
                        let blk = world.get_block(IVec3::new(ix, sy, iz));
                        matches!(blk, BlockId::Lava | BlockId::Cactus)
                            || (!blk.is_solid()
                                && sy > 0
                                && world.get_block(IVec3::new(ix, sy - 1, iz)) == BlockId::Lava)
                    });
                    if air_hazard || floor_hazard {
                        break;
                    }
                    if support.iter().any(|&(x, z)| {
                        world
                            .get_block(IVec3::new(x.floor() as i32, sy, z.floor() as i32))
                            .is_solid()
                    }) {
                        found_drop = Some(dy_drop);
                        break;
                    }
                }
                let Some(dy_drop) = found_drop else {
                    continue;
                };
                0.08 * (dy_drop as f32)
            };

            let score = offset.cos() - vertical_penalty;
            if best.map_or(true, |(best_score, _)| score > best_score) {
                best = Some((score, yaw));
            }
        }

        best.map(|(_, yaw)| yaw)
    }

    /// Damage source for `Mob::hurt`, separating entity knockback from environmental hazards.
    pub fn hurt(&mut self, damage: f32, source: MobDamageSource) {
        if self.is_dead || self.is_invulnerable() {
            return;
        }
        self.health -= damage;
        self.hurt_timer = 0.35;
        self.panic_timer = 5.0;

        if let MobDamageSource::Attack { knockback_dir } = source {
            let horiz_sq = knockback_dir.x * knockback_dir.x + knockback_dir.z * knockback_dir.z;
            let (hx, hz) = if horiz_sq > 1e-4 {
                let inv = horiz_sq.sqrt().recip();
                (knockback_dir.x * inv, knockback_dir.z * inv)
            } else {
                (0.0, 1.0)
            };
            let (base_horiz, base_vert) = match self.kind {
                MobKind::IronGolem => (2.0, 2.6),
                MobKind::FallenGuardian => (2.6, 3.0),
                _ => (7.2, 6.2),
            };
            let (h_scale, v_scale) = if self.in_water {
                (0.25, 0.25)
            } else if self.on_ground {
                (1.0, 1.0)
            } else {
                (1.35, 1.15)
            };
            let (kb_horiz, kb_vert) = (base_horiz * h_scale, base_vert * v_scale);
            // DLACZEGO: Przy grawitacji MOB_GRAVITY = 22.0 poprzedni impuls (2.2 / 1.6) trwał ~0.14 s
            // i był natychmiast tłumiony przez AI pościgu. Zerowanie części starego pędu daje wyraźny łuk odrzutu.
            self.velocity.x = self.velocity.x * 0.25 + hx * kb_horiz;
            self.velocity.z = self.velocity.z * 0.25 + hz * kb_horiz;
            self.velocity.y = kb_vert;
            self.on_ground = false;
        }

        if self.health <= 0.0 {
            self.health = 0.0;
            self.is_dead = true;
            self.death_timer = 0.0;
            if !self.is_silent() {
                self.pending_sound = Some(self.kind.death_sound());
            }
        } else if !self.is_silent() {
            self.pending_sound = Some(self.kind.hurt_sound());
        }
    }

    pub fn take_damage(&mut self, damage: f32, knockback_dir: Vec3) {
        self.hurt(damage, MobDamageSource::Attack { knockback_dir });
    }

    pub(super) fn apply_movement<W: MobWorldView + ?Sized>(&mut self, dt: f32, world: &W) -> bool {
        let scale = if self.is_baby { 0.5 } else { 1.0 };
        let hw = self.kind.half_width() * scale;
        let h = self.kind.height() * scale;
        let aabb_at = |p: Vec3| -> (Vec3, Vec3) {
            (
                Vec3::new(p.x - hw, p.y, p.z - hw),
                Vec3::new(p.x + hw, p.y + h, p.z + hw),
            )
        };

        let mut hit_wall = false;
        let step_height = 1.05;

        let dx = self.velocity.x * dt;
        if dx.abs() > 1e-6 {
            let test_x = Vec3::new(self.pos.x + dx, self.pos.y, self.pos.z);
            let (min_x, max_x) = aabb_at(test_x);
            if world.box_collides(min_x, max_x) {
                let (head_min, head_max) =
                    aabb_at(Vec3::new(self.pos.x, self.pos.y + step_height, self.pos.z));
                let (step_min, step_max) = aabb_at(Vec3::new(
                    self.pos.x + dx,
                    self.pos.y + step_height,
                    self.pos.z,
                ));
                if self.on_ground
                    && !world.box_collides(head_min, head_max)
                    && !world.box_collides(step_min, step_max)
                {
                    self.pos.x += dx;
                    self.pos.y += 1.0;
                } else {
                    self.velocity.x = 0.0;
                    hit_wall = true;
                }
            } else {
                self.pos.x = test_x.x;
            }
        }

        let dz = self.velocity.z * dt;
        if dz.abs() > 1e-6 {
            let test_z = Vec3::new(self.pos.x, self.pos.y, self.pos.z + dz);
            let (min_z, max_z) = aabb_at(test_z);
            if world.box_collides(min_z, max_z) {
                let (head_min, head_max) =
                    aabb_at(Vec3::new(self.pos.x, self.pos.y + step_height, self.pos.z));
                let (step_min, step_max) = aabb_at(Vec3::new(
                    self.pos.x,
                    self.pos.y + step_height,
                    self.pos.z + dz,
                ));
                if self.on_ground
                    && !world.box_collides(head_min, head_max)
                    && !world.box_collides(step_min, step_max)
                {
                    self.pos.z += dz;
                    self.pos.y += 1.0;
                } else {
                    self.velocity.z = 0.0;
                    hit_wall = true;
                }
            } else {
                self.pos.z = test_z.z;
            }
        }

        self.on_ground = false;
        let dy = self.velocity.y * dt;
        let test_y = Vec3::new(self.pos.x, self.pos.y + dy, self.pos.z);
        let (min_y, max_y) = aabb_at(test_y);
        if world.box_collides(min_y, max_y) {
            if self.velocity.y <= 0.0 {
                self.on_ground = true;
            }
            self.velocity.y = 0.0;
        } else {
            self.pos.y = test_y.y;
        }

        hit_wall
    }
}
