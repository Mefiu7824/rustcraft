//! Client-side cosmetic particle system for block breaking, explosions, combat, drowning, and breeding.
//! Mutates transient visual `Particle` entries; does not alter authoritative gameplay simulation.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::core::math::Vec3;

/// An individual particle instance with position, velocity, RGB tint, lifetime, and size.
#[derive(Clone, Copy)]
pub struct Particle {
    /// World position of the particle.
    pub pos: Vec3,
    /// Velocity vector in units/sec.
    pub vel: Vec3,
    /// RGB color modulation.
    pub color: [f32; 3],
    /// Remaining lifetime in seconds.
    pub life: f32,
    /// Render size in world units.
    pub size: f32,
}

struct ParticleRng(u64);

impl ParticleRng {
    fn from_block_pos(pos: Vec3) -> Self {
        let mut h = DefaultHasher::new();
        (pos.x as i32, pos.y as i32, pos.z as i32).hash(&mut h);
        Self(h.finish())
    }

    fn from_world_pos(pos: Vec3) -> Self {
        let mut h = DefaultHasher::new();
        (pos.x as i32, (pos.y * 100.0) as i32, pos.z as i32).hash(&mut h);
        Self(h.finish())
    }

    #[inline]
    fn next_f32(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f32) / (u32::MAX as f32)
    }
}

/// Particle manager managing active particles, physics integration, and emitter helpers.
pub struct ParticleSystem {
    /// Active particle buffer.
    pub particles: Vec<Particle>,
}

impl Default for ParticleSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl ParticleSystem {
    /// Creates an empty particle system.
    pub fn new() -> Self {
        ParticleSystem { particles: Vec::new() }
    }

    /// Spawns a burst of particles at `pos` matching the block's face color.
    pub fn spawn_block_break(&mut self, pos: Vec3, color: [f32; 3]) {
        let mut rng = ParticleRng::from_block_pos(pos);
        for _ in 0..12 {
            let vx = (rng.next_f32() - 0.5) * 5.0;
            let vy = rng.next_f32() * 5.0 + 1.0;
            let vz = (rng.next_f32() - 0.5) * 5.0;
            let brightness = 0.75 + rng.next_f32() * 0.5;
            self.particles.push(Particle {
                pos: Vec3::new(pos.x + 0.5, pos.y + 0.5, pos.z + 0.5),
                vel: Vec3::new(vx, vy, vz),
                color: [color[0] * brightness, color[1] * brightness, color[2] * brightness],
                life: 0.4 + rng.next_f32() * 0.3,
                size: 0.05 + rng.next_f32() * 0.06,
            });
        }
    }

    /// Spawns an explosive fire-and-smoke effect (e.g. for TNT).
    pub fn spawn_explosion(&mut self, pos: Vec3) {
        let mut rng = ParticleRng::from_block_pos(pos);
        for _ in 0..60 {
            let vx = (rng.next_f32() - 0.5) * 16.0;
            let vy = (rng.next_f32() - 0.2) * 16.0;
            let vz = (rng.next_f32() - 0.5) * 16.0;
            let is_fire = rng.next_f32() > 0.3;
            let color = if is_fire {
                [1.0, 0.3 + rng.next_f32() * 0.5, 0.05]
            } else {
                [0.25, 0.25, 0.25]
            };
            self.particles.push(Particle {
                pos: Vec3::new(pos.x + 0.5, pos.y + 0.5, pos.z + 0.5),
                vel: Vec3::new(vx, vy, vz),
                color,
                life: 0.5 + rng.next_f32() * 0.6,
                size: 0.12 + rng.next_f32() * 0.15,
            });
        }
    }

    /// Spawns fire and smoke particles when an item or entity burns in lava.
    pub fn spawn_lava_burn(&mut self, pos: Vec3) {
        let mut rng = ParticleRng::from_world_pos(pos);
        for _ in 0..16 {
            let vx = (rng.next_f32() - 0.5) * 2.5;
            let vy = rng.next_f32() * 4.0 + 1.5;
            let vz = (rng.next_f32() - 0.5) * 2.5;
            let is_smoke = rng.next_f32() > 0.5;
            let color = if is_smoke {
                [0.2, 0.2, 0.2]
            } else {
                [1.0, 0.25 + rng.next_f32() * 0.45, 0.02]
            };
            self.particles.push(Particle {
                pos,
                vel: Vec3::new(vx, vy, vz),
                color,
                life: 0.35 + rng.next_f32() * 0.35,
                size: 0.08 + rng.next_f32() * 0.08,
            });
        }
    }

    /// Spawns hit impact sparks (critical / damage flashes).
    pub fn spawn_mob_hit(&mut self, pos: Vec3) {
        let mut rng = ParticleRng::from_world_pos(pos);
        for _ in 0..10 {
            let vx = (rng.next_f32() - 0.5) * 4.0;
            let vy = rng.next_f32() * 3.5 + 1.0;
            let vz = (rng.next_f32() - 0.5) * 4.0;
            let is_crit = rng.next_f32() > 0.4;
            let color = if is_crit { [0.95, 0.20, 0.15] } else { [0.95, 0.85, 0.20] };
            self.particles.push(Particle {
                pos,
                vel: Vec3::new(vx, vy, vz),
                color,
                life: 0.3 + rng.next_f32() * 0.25,
                size: 0.06 + rng.next_f32() * 0.05,
            });
        }
    }

    /// Spawns a Minecraft-style white smoke cloud ("poof") upon mob death.
    pub fn spawn_mob_death_poof(&mut self, pos: Vec3) {
        let mut rng = ParticleRng::from_world_pos(pos);
        for _ in 0..30 {
            let vx = (rng.next_f32() - 0.5) * 3.2;
            let vy = rng.next_f32() * 2.2 + 0.4;
            let vz = (rng.next_f32() - 0.5) * 3.2;
            let shade = 0.75 + rng.next_f32() * 0.24;
            self.particles.push(Particle {
                pos: Vec3::new(
                    pos.x + (rng.next_f32() - 0.5) * 0.4,
                    pos.y + (rng.next_f32() - 0.5) * 0.4,
                    pos.z + (rng.next_f32() - 0.5) * 0.4,
                ),
                vel: Vec3::new(vx, vy, vz),
                color: [shade, shade, shade],
                life: 0.6 + rng.next_f32() * 0.5,
                size: 0.14 + rng.next_f32() * 0.12,
            });
        }
    }

    /// Spawns water bubble particles when an entity is submerged and drowning.
    pub fn spawn_drown_bubbles(&mut self, pos: Vec3) {
        let mut rng = ParticleRng::from_world_pos(pos);
        for _ in 0..12 {
            let vx = (rng.next_f32() - 0.5) * 1.6;
            let vy = rng.next_f32() * 2.2 + 0.8;
            let vz = (rng.next_f32() - 0.5) * 1.6;
            self.particles.push(Particle {
                pos: Vec3::new(
                    pos.x + (rng.next_f32() - 0.5) * 0.5,
                    pos.y + (rng.next_f32() - 0.5) * 0.3 - 0.2,
                    pos.z + (rng.next_f32() - 0.5) * 0.5,
                ),
                vel: Vec3::new(vx, vy, vz),
                color: [0.65 + rng.next_f32() * 0.3, 0.88 + rng.next_f32() * 0.12, 1.0],
                life: 0.5 + rng.next_f32() * 0.4,
                size: 0.06 + rng.next_f32() * 0.05,
            });
        }
    }

    /// Spawns floating heart particles for animal breeding/love mode.
    pub fn spawn_hearts(&mut self, pos: Vec3) {
        let mut rng = ParticleRng::from_world_pos(pos);
        for _ in 0..7 {
            let vx = (rng.next_f32() - 0.5) * 0.8;
            let vy = rng.next_f32() * 1.5 + 0.8;
            let vz = (rng.next_f32() - 0.5) * 0.8;
            self.particles.push(Particle {
                pos: Vec3::new(
                    pos.x + (rng.next_f32() - 0.5) * 0.4,
                    pos.y + rng.next_f32() * 0.4,
                    pos.z + (rng.next_f32() - 0.5) * 0.4,
                ),
                vel: Vec3::new(vx, vy, vz),
                color: [0.95, 0.18 + rng.next_f32() * 0.1, 0.32 + rng.next_f32() * 0.1],
                life: 0.8 + rng.next_f32() * 0.5,
                size: 0.09 + rng.next_f32() * 0.05,
            });
        }
    }

    /// Spawns green growth sparkle particles for bonemeal or baby growth.
    pub fn spawn_growth(&mut self, pos: Vec3) {
        let mut rng = ParticleRng::from_world_pos(pos);
        for _ in 0..14 {
            let vx = (rng.next_f32() - 0.5) * 1.2;
            let vy = rng.next_f32() * 2.0 + 0.6;
            let vz = (rng.next_f32() - 0.5) * 1.2;
            let is_gold = rng.next_f32() > 0.6;
            let color = if is_gold { [0.92, 0.88, 0.25] } else { [0.22, 0.92, 0.32] };
            self.particles.push(Particle {
                pos: Vec3::new(
                    pos.x + (rng.next_f32() - 0.5) * 0.6,
                    pos.y + rng.next_f32() * 0.5,
                    pos.z + (rng.next_f32() - 0.5) * 0.6,
                ),
                vel: Vec3::new(vx, vy, vz),
                color,
                life: 0.6 + rng.next_f32() * 0.4,
                size: 0.07 + rng.next_f32() * 0.05,
            });
        }
    }

    /// Spawns violet/crimson burst particles upon portal ignition.
    pub fn spawn_portal_burst(&mut self, pos: Vec3) {
        let mut rng = ParticleRng::from_world_pos(pos);
        for _ in 0..24 {
            let vx = (rng.next_f32() - 0.5) * 3.5;
            let vy = rng.next_f32() * 3.0 + 0.5;
            let vz = (rng.next_f32() - 0.5) * 3.5;
            let color = if rng.next_f32() > 0.35 {
                [0.72, 0.20, 0.95]
            } else {
                [0.98, 0.45, 0.25]
            };
            self.particles.push(Particle {
                pos,
                vel: Vec3::new(vx, vy, vz),
                color,
                life: 0.45 + rng.next_f32() * 0.45,
                size: 0.08 + rng.next_f32() * 0.06,
            });
        }
    }

    /// Spawns subtle glowing rim particles along the 4 inner edges of a seamless portal frame.
    pub fn spawn_portal_rim(&mut self, corners: [Vec3; 4], seed_time: f32) {
        let mut rng = ParticleRng::from_world_pos(Vec3::new(
            corners[0].x + seed_time * 13.7,
            corners[0].y + seed_time * 7.3,
            corners[0].z,
        ));
        let edge = ((rng.next_f32() * 4.0) as usize).min(3);
        let a = corners[edge];
        let b = corners[(edge + 1) % 4];
        let t = rng.next_f32();
        let pos = a.lerp(b, t);
        let color = if rng.next_f32() > 0.3 {
            [0.65, 0.18, 0.92]
        } else {
            [0.92, 0.28, 0.68]
        };
        self.particles.push(Particle {
            pos,
            vel: Vec3::new(
                (rng.next_f32() - 0.5) * 0.25,
                0.35 + rng.next_f32() * 0.35,
                (rng.next_f32() - 0.5) * 0.25,
            ),
            color,
            life: 0.35 + rng.next_f32() * 0.35,
            size: 0.055 + rng.next_f32() * 0.035,
        });
    }

    /// Spawns a configurable particle burst initiated by server-side scripting (`ParticleBurst` packet).
    pub fn spawn_custom_burst(
        &mut self,
        kind: &str,
        pos: Vec3,
        count: u16,
        spread: f32,
        color: [f32; 3],
    ) {
        let clamped_count = count.clamp(1, 512) as usize;
        let clamped_spread = if spread.is_finite() {
            spread.clamp(0.05, 8.0)
        } else {
            0.5
        };
        let mut rng = ParticleRng::from_world_pos(pos);
        let kind_lower = kind.trim().to_ascii_lowercase();
        for _ in 0..clamped_count {
            let offset = Vec3::new(
                (rng.next_f32() - 0.5) * 2.0 * clamped_spread,
                (rng.next_f32() - 0.3) * 2.0 * clamped_spread,
                (rng.next_f32() - 0.5) * 2.0 * clamped_spread,
            );
            let (vel, p_color, life, size) = match kind_lower.as_str() {
                "flame" | "fire" => (
                    Vec3::new(
                        (rng.next_f32() - 0.5) * 1.4,
                        1.2 + rng.next_f32() * 1.8,
                        (rng.next_f32() - 0.5) * 1.4,
                    ),
                    [
                        (color[0] * 0.4 + 0.6).min(1.0),
                        (color[1] * 0.5 + 0.25 + rng.next_f32() * 0.25).min(1.0),
                        color[2] * 0.35,
                    ],
                    0.45 + rng.next_f32() * 0.35,
                    0.07 + rng.next_f32() * 0.05,
                ),
                "heart" | "hearts" => (
                    Vec3::new(
                        (rng.next_f32() - 0.5) * 0.9,
                        1.0 + rng.next_f32() * 1.3,
                        (rng.next_f32() - 0.5) * 0.9,
                    ),
                    [
                        (color[0] * 0.5 + 0.5).min(1.0),
                        (color[1] * 0.5 + 0.12).min(1.0),
                        (color[2] * 0.5 + 0.22).min(1.0),
                    ],
                    0.7 + rng.next_f32() * 0.45,
                    0.08 + rng.next_f32() * 0.04,
                ),
                "smoke" => (
                    Vec3::new(
                        (rng.next_f32() - 0.5) * 1.8,
                        0.7 + rng.next_f32() * 1.5,
                        (rng.next_f32() - 0.5) * 1.8,
                    ),
                    {
                        let s = 0.25 + rng.next_f32() * 0.4;
                        [
                            color[0] * 0.4 + s * 0.6,
                            color[1] * 0.4 + s * 0.6,
                            color[2] * 0.4 + s * 0.6,
                        ]
                    },
                    0.65 + rng.next_f32() * 0.45,
                    0.11 + rng.next_f32() * 0.08,
                ),
                "portal" | "magic" => (
                    Vec3::new(
                        (rng.next_f32() - 0.5) * 2.8,
                        0.4 + rng.next_f32() * 2.4,
                        (rng.next_f32() - 0.5) * 2.8,
                    ),
                    [
                        (color[0] * 0.65 + 0.25).clamp(0.0, 1.0),
                        (color[1] * 0.65 + 0.1).clamp(0.0, 1.0),
                        (color[2] * 0.65 + 0.35).clamp(0.0, 1.0),
                    ],
                    0.5 + rng.next_f32() * 0.45,
                    0.06 + rng.next_f32() * 0.05,
                ),
                "bubble" | "bubbles" => (
                    Vec3::new(
                        (rng.next_f32() - 0.5) * 1.4,
                        1.0 + rng.next_f32() * 2.0,
                        (rng.next_f32() - 0.5) * 1.4,
                    ),
                    [
                        (color[0] * 0.5 + 0.3).clamp(0.0, 1.0),
                        (color[1] * 0.5 + 0.45).clamp(0.0, 1.0),
                        (color[2] * 0.5 + 0.5).clamp(0.0, 1.0),
                    ],
                    0.5 + rng.next_f32() * 0.4,
                    0.06 + rng.next_f32() * 0.04,
                ),
                _ => {
                    let bright = 0.8 + rng.next_f32() * 0.3;
                    (
                        Vec3::new(
                            (rng.next_f32() - 0.5) * 3.2 * clamped_spread.max(0.4),
                            0.6 + rng.next_f32() * 2.6,
                            (rng.next_f32() - 0.5) * 3.2 * clamped_spread.max(0.4),
                        ),
                        [
                            (color[0] * bright).clamp(0.0, 1.0),
                            (color[1] * bright).clamp(0.0, 1.0),
                            (color[2] * bright).clamp(0.0, 1.0),
                        ],
                        0.45 + rng.next_f32() * 0.4,
                        0.06 + rng.next_f32() * 0.05,
                    )
                }
            };
            self.particles.push(Particle {
                pos: pos + offset,
                vel,
                color: p_color,
                life,
                size,
            });
        }
    }

    /// Advances simulation of all active particles by `dt` seconds, applying gravity and drag.
    pub fn update(&mut self, dt: f32) {
        const GRAVITY: f32 = 8.0;
        self.particles.retain_mut(|p| {
            p.vel.y -= GRAVITY * dt;
            p.vel.x *= (1.0 - 1.5 * dt).max(0.0);
            p.vel.z *= (1.0 - 1.5 * dt).max(0.0);
            p.pos = p.pos + p.vel * dt;
            p.life -= dt;
            p.life > 0.0
        });
    }

    /// Spawns 4 small food-textured crumb particles near `mouth_pos`, drifting outward as the player chews.
    pub fn spawn_food_crumbs(
        &mut self,
        mouth_pos: Vec3,
        forward: Vec3,
        palette: &[[f32; 3]],
        seed: u64,
    ) {
        if palette.is_empty() {
            return;
        }
        let mut h = DefaultHasher::new();
        (
            mouth_pos.x.to_bits(),
            mouth_pos.y.to_bits(),
            mouth_pos.z.to_bits(),
            seed,
        )
            .hash(&mut h);
        let mut rng = ParticleRng(h.finish());
        let fwd = if forward.length_sq() > 1e-6 {
            forward.normalized()
        } else {
            Vec3::new(0.0, 0.0, -1.0)
        };
        let mut right = fwd.cross(Vec3::new(0.0, 1.0, 0.0));
        if right.length_sq() < 1e-6 {
            right = Vec3::new(1.0, 0.0, 0.0);
        } else {
            right = right.normalized();
        }
        let up = right.cross(fwd).normalized();

        for i in 0..4usize {
            let base_col = palette[i % palette.len()];
            let bright = 0.85 + rng.next_f32() * 0.30;
            let jitter_pos = right * ((rng.next_f32() - 0.5) * 0.14)
                + up * ((rng.next_f32() - 0.5) * 0.08)
                + fwd * (rng.next_f32() * 0.08);
            let vel = fwd * (0.45 + rng.next_f32() * 0.7)
                + right * ((rng.next_f32() - 0.5) * 1.1)
                + up * (0.5 + rng.next_f32() * 0.9);
            self.particles.push(Particle {
                pos: mouth_pos + jitter_pos,
                vel,
                color: [
                    (base_col[0] * bright).clamp(0.0, 1.0),
                    (base_col[1] * bright).clamp(0.0, 1.0),
                    (base_col[2] * bright).clamp(0.0, 1.0),
                ],
                life: 0.28 + rng.next_f32() * 0.18,
                size: 0.032 + rng.next_f32() * 0.023,
            });
        }
    }
}

/// Samples up to 8 opaque texels from `food`'s atlas texture for chewing crumb particles.
pub fn sample_food_crumb_palette(
    atlas: &crate::features::rendering::atlas::TextureAtlas,
    food: crate::features::blocks::BlockId,
) -> [[f32; 3]; 8] {
    use crate::features::blocks::Face;
    use crate::features::rendering::atlas::TEX_SIZE;

    let fallback = food.face_color(Face::Top);
    let tex = atlas.get(food.texture_id(Face::Top));
    let sample_coords = [
        (4usize, 4usize),
        (11, 4),
        (6, 7),
        (10, 8),
        (5, 10),
        (9, 11),
        (8, 5),
        (7, 12),
    ];
    let mut palette = [fallback; 8];
    let mut found = 0usize;
    for (sx, sy) in sample_coords {
        let idx = (sy % TEX_SIZE) * TEX_SIZE + (sx % TEX_SIZE);
        if let Some(&px) = tex.texels.get(idx) {
            if px[0] >= 0.0 && px[1] >= 0.0 && px[2] >= 0.0 {
                palette[found] = px;
                found += 1;
            }
        }
    }
    if found == 0 {
        for px in &tex.texels {
            if px[0] >= 0.0 && px[1] >= 0.0 && px[2] >= 0.0 {
                palette[found] = *px;
                found += 1;
                if found >= 8 {
                    break;
                }
            }
        }
    } else if found < 8 {
        for i in found..8 {
            palette[i] = palette[i % found];
        }
    }
    palette
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::blocks::BlockId;
    use crate::features::rendering::atlas::TextureAtlas;

    #[test]
    fn food_crumb_palette_and_spawn_produce_small_mouth_particles() {
        let atlas = TextureAtlas::generate();
        let palette = sample_food_crumb_palette(&atlas, BlockId::Apple);
        assert!(palette.iter().any(|c| c[0] > 0.2));

        let mut sys = ParticleSystem::new();
        let mouth = Vec3::new(10.0, 65.5, 10.0);
        sys.spawn_food_crumbs(mouth, Vec3::new(0.0, 0.0, -1.0), &palette, 42);
        assert_eq!(sys.particles.len(), 4);
        for p in &sys.particles {
            assert!((p.pos - mouth).length() < 0.3);
            assert!(p.size >= 0.03 && p.size <= 0.06);
            assert!(p.life > 0.2 && p.life <= 0.5);
        }
    }
}
