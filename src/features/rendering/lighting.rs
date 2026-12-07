//! Shared lighting and chunk spawn animation curves across software, WGPU, and PS Vita GXM.
//! Pure deterministic math with zero platform `#[cfg]`.

use std::collections::HashMap;

use crate::core::math::{IVec3, Vec3};
use crate::features::world::World;

/// Default unattenuated entity light `(sky_light, block_light)` used when Entity Lighting is disabled.
pub const DEFAULT_ENTITY_LIGHT: (f32, f32) = (1.0, 0.0);

const ENTITY_LIGHT_SMOOTH_RATE: f32 = 14.0;

#[derive(Clone, Copy, Debug)]
struct EntityLightEntry {
    sky: f32,
    block: f32,
    last_frame: u64,
}

/// Temporally smoothed per-entity `(sky_light, block_light)` cache to prevent boundary flicker.
#[derive(Default)]
pub struct EntityLightCache {
    frame: u64,
    entries: HashMap<u64, EntityLightEntry>,
}

impl EntityLightCache {
    pub fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        if self.frame % 60 == 0 {
            let cur = self.frame;
            self.entries
                .retain(|_, e| cur.saturating_sub(e.last_frame) <= 120);
        }
    }

    pub fn sample(
        &mut self,
        key: u64,
        target: (f32, f32),
        dt: f32,
        enabled: bool,
    ) -> (f32, f32) {
        if !enabled {
            return DEFAULT_ENTITY_LIGHT;
        }
        let target_sky = target.0.clamp(0.0, 1.0);
        let target_block = target.1.clamp(0.0, 1.0);
        let frame = self.frame;
        if let Some(entry) = self.entries.get_mut(&key) {
            if frame.saturating_sub(entry.last_frame) > 4 {
                entry.sky = target_sky;
                entry.block = target_block;
            } else {
                let alpha = (1.0 - (-dt.clamp(0.0, 0.25) * ENTITY_LIGHT_SMOOTH_RATE).exp())
                    .clamp(0.0, 1.0);
                entry.sky += (target_sky - entry.sky) * alpha;
                entry.block += (target_block - entry.block) * alpha;
            }
            entry.last_frame = frame;
            (entry.sky, entry.block)
        } else {
            self.entries.insert(
                key,
                EntityLightEntry {
                    sky: target_sky,
                    block: target_block,
                    last_frame: frame,
                },
            );
            (target_sky, target_block)
        }
    }
}

/// Samples raw `(sky_light, block_light)` at `pos + height_offset`, stepping up 1 block if inside an opaque block.
pub fn sample_entity_light_target(
    world: &World,
    pos: Vec3,
    height_offset: f32,
) -> (f32, f32) {
    let base = IVec3::new(
        pos.x.floor() as i32,
        (pos.y + height_offset).floor() as i32,
        pos.z.floor() as i32,
    );
    let sample_pos = if world.get_block(base).is_opaque() {
        base + IVec3::new(0, 1, 0)
    } else {
        base
    };
    world.sample_block_lights(sample_pos)
}

/// Computes vertical Y pop-in animation offset for newly streamed chunks.
#[inline]
pub fn chunk_spawn_y_offset(chunk_anim: bool, total_time: f32, spawn_time: f32) -> f32 {
    if !chunk_anim {
        return 0.0;
    }
    let elapsed = total_time - spawn_time;
    if (0.0..0.35).contains(&elapsed) {
        let t = (elapsed / 0.35).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        (1.0 - ease) * -14.0
    } else {
        0.0
    }
}

/// Computes RGB entity/dynamic-geometry lighting matching the PC software rasterizer curve.
#[inline(always)]
pub fn compute_entity_light_rgb(
    ao: f32,
    sky_light: f32,
    block_light: f32,
    daylight: f32,
    brightness: f32,
) -> [f32; 3] {
    let sky_lit = sky_light * daylight;
    let natural_r = 1.14 * sky_lit;
    let natural_g = 1.12 * sky_lit;
    let natural_b = 1.10 * sky_lit;

    let torch_r = 1.30 * block_light;
    let torch_g = 0.88 * block_light;
    let torch_b = 0.42 * block_light;

    let ambient_boost = brightness * 0.16;
    let bright_scale = 1.0 + brightness * 0.22;
    [
        (((natural_r + torch_r + 0.045 + ambient_boost) * ao) * bright_scale).clamp(0.04, 1.45),
        (((natural_g + torch_g + 0.045 + ambient_boost) * ao) * bright_scale).clamp(0.04, 1.45),
        (((natural_b + torch_b + 0.055 + ambient_boost) * ao) * bright_scale).clamp(0.04, 1.45),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::blocks::BlockId;
    use crate::features::world::DimensionId;

    #[test]
    fn disabled_entity_lighting_returns_default_unattenuated() {
        let mut cache = EntityLightCache::default();
        cache.begin_frame();
        assert_eq!(
            cache.sample(42, (0.05, 0.8), 1.0 / 60.0, false),
            DEFAULT_ENTITY_LIGHT
        );
    }

    #[test]
    fn entity_light_cache_snaps_initial_and_smooths_transitions() {
        let mut cache = EntityLightCache::default();
        cache.begin_frame();
        let initial = cache.sample(7, (1.0, 0.0), 1.0 / 60.0, true);
        assert!((initial.0 - 1.0).abs() < 1e-5);
        assert!((initial.1 - 0.0).abs() < 1e-5);

        cache.begin_frame();
        let step1 = cache.sample(7, (0.0, 0.8), 1.0 / 60.0, true);
        assert!(step1.0 < 0.99 && step1.0 > 0.1, "must ease instead of snapping: {}", step1.0);
        assert!(step1.1 > 0.01 && step1.1 < 0.75, "block light must ease in: {}", step1.1);

        let mut final_light = step1;
        for _ in 0..30 {
            cache.begin_frame();
            final_light = cache.sample(7, (0.0, 0.8), 1.0 / 60.0, true);
        }
        assert!(final_light.0 < 0.02);
        assert!((final_light.1 - 0.8).abs() < 0.02);
    }

    #[test]
    fn sample_entity_light_target_reflects_roof_and_torch() {
        use crate::features::world::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

        let mut world = World::new_client(DimensionId::Overworld);
        world.chunks.insert(
            (0, 0),
            Chunk::new(
                0,
                0,
                vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize],
                false,
            ),
        );
        let pos = Vec3::new(8.5, 4.0, 8.5);
        let open = sample_entity_light_target(&world, pos, 0.5);
        assert!((open.0 - 1.0).abs() < 1e-5);
        assert!(open.1 < 1e-5);

        for dx in -2..=2 {
            for dz in -2..=2 {
                world.set_block(IVec3::new(8 + dx, 14, 8 + dz), BlockId::Stone);
            }
        }
        let roofed = sample_entity_light_target(&world, pos, 0.5);
        assert!(roofed.0 < 0.1, "roofed entity should lose sky light, got {}", roofed.0);

        world.set_block(IVec3::new(9, 4, 8), BlockId::Torch);
        let torch_lit = sample_entity_light_target(&world, pos, 0.5);
        assert!(torch_lit.1 > 0.7, "torch next to entity should provide block light, got {}", torch_lit.1);
    }
}
