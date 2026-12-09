//! Klienckie zabarwienie biomu oraz próbkowanie akustyki środowiskowej (~3 Hz) dla silnika audio.
//! Autorytatywne witalności gracza (HP, głód, tlen, ogień, upadek, void) oblicza wyłącznie `ServerCore`.

use crate::core::math::{IVec3, Vec3};
use crate::world::block::BlockId;

use super::super::RustCraftApp;

impl RustCraftApp {
    pub(super) fn update_ambient_and_biome(&mut self, dt: f32, is_sprinting: bool, in_water: bool) {
        if self.player.fire_timer > 0.0 {
            self.player.fire_timer = (self.player.fire_timer - dt).max(0.0);
        }
        let horiz_speed = self.horiz_velocity.length();
        let block_below_pos = IVec3::new(
            self.camera.position.x.floor() as i32,
            (self.camera.position.y - self.current_eye_offset - 0.2).floor() as i32,
            self.camera.position.z.floor() as i32,
        );
        let block_below = self.world.get_block(block_below_pos);

        let p_block = self.camera.position.floor_to_ivec();
        let in_rether = self.world.active_dimension == crate::world::DimensionId::Rether;
        let target_tint = if in_rether {
            [1.12, 0.90, 0.86]
        } else {
            let current_biome = self.world.get_biome_at(p_block.x, p_block.z);
            let unlocked = self.achievements.visit_biome(current_biome);
            self.process_achievement_unlocks(unlocked);
            let q_bio = self
                .quests
                .sync_biomes(self.achievements.visited_biome_count());
            self.process_quest_completions(q_bio);
            current_biome.color_filter()
        };
        let factor = (1.0 - (-1.8 * dt).exp()).clamp(0.0, 1.0);
        for i in 0..3 {
            self.biome_filter_tint[i] += (target_tint[i] - self.biome_filter_tint[i]) * factor;
        }

        // DLACZEGO: Scan full column above head every frame so stepping under any roof or cave
        // begins fading rain immediately without waiting for the 0.35s ambient probe or y < 55.
        let mut solid_above = 0u32;
        if !in_rether {
            let start_y = (p_block.y + 1).max(0);
            for y in start_y..crate::features::world::CHUNK_SIZE_Y {
                if self.world.get_block(IVec3::new(p_block.x, y, p_block.z)).is_solid() {
                    solid_above += 1;
                    if solid_above >= 4 {
                        break;
                    }
                }
            }
        }
        let sky_exposed_now = !in_rether && solid_above == 0;
        self.cached_ambient_ctx.sky_exposed = sky_exposed_now;
        self.cached_ambient_ctx.rain_intensity = if in_rether {
            0.0
        } else {
            self.world.weather.rain_strength
        };

        self.ambient_probe_timer -= dt;
        if self.ambient_probe_timer <= 0.0 {
            self.ambient_probe_timer = 0.35;
            let biome = self.world.get_biome_at(p_block.x, p_block.z);
            let is_desert = !in_rether
                && matches!(
                    biome,
                    crate::world::Biome::Desert | crate::world::Biome::Badlands
                );

            let is_underground = in_rether || solid_above >= 3;
            let sky_exposed = sky_exposed_now;

            let mut near_water = in_water;
            let mut water_pos = if in_water {
                Some(self.camera.position)
            } else {
                None
            };
            let mut near_lava = block_below == BlockId::Lava;
            let mut lava_pos = if near_lava {
                Some(self.camera.position)
            } else {
                None
            };
            let mut near_leaves = false;
            let mut leaves_pos = None;
            let mut near_sand = block_below == BlockId::Sand;
            let mut sand_pos = if near_sand {
                Some(self.camera.position)
            } else {
                None
            };

            const PROBE_OFFSETS: [(i32, i32, i32); 22] = [
                (2, -1, 0), (-2, -1, 0), (0, -1, 2), (0, -1, -2),
                (3, 0, 0), (-3, 0, 0), (0, 0, 3), (0, 0, -3),
                (5, 1, 2), (-5, 1, -2), (2, 2, 5), (-2, 2, -5),
                (0, 3, 0), (0, -2, 0), (4, -1, 4), (-4, -1, -4),
                (6, 0, -3), (-6, 0, 3), (2, 4, 2), (-2, 4, -2),
                (4, -2, 0), (0, -2, 4),
            ];

            for &(ox, oy, oz) in &PROBE_OFFSETS {
                let probe = IVec3::new(p_block.x + ox, p_block.y + oy, p_block.z + oz);
                let b = self.world.get_block(probe);
                if b == BlockId::Lava && !near_lava {
                    near_lava = true;
                    lava_pos = Some(Vec3::new(
                        probe.x as f32 + 0.5,
                        probe.y as f32 + 0.5,
                        probe.z as f32 + 0.5,
                    ));
                } else if matches!(b, BlockId::Water | BlockId::Kelp | BlockId::Seagrass) && !near_water {
                    near_water = true;
                    water_pos = Some(Vec3::new(
                        probe.x as f32 + 0.5,
                        probe.y as f32 + 0.5,
                        probe.z as f32 + 0.5,
                    ));
                } else if b.is_leaf() && !near_leaves {
                    near_leaves = true;
                    leaves_pos = Some(Vec3::new(
                        probe.x as f32 + 0.5,
                        probe.y as f32 + 0.5,
                        probe.z as f32 + 0.5,
                    ));
                } else if b == BlockId::Sand && !near_sand {
                    near_sand = true;
                    sand_pos = Some(Vec3::new(
                        probe.x as f32 + 0.5,
                        probe.y as f32 + 0.5,
                        probe.z as f32 + 0.5,
                    ));
                }
            }

            let (reverb_wet, reverb_decay_seconds) =
                self.world.calculate_acoustic_reverb(self.camera.position);
            self.cached_ambient_ctx = crate::audio::AmbientContext {
                is_underground,
                in_rether,
                sky_exposed,
                near_water,
                water_pos,
                near_lava,
                lava_pos,
                near_leaves,
                leaves_pos,
                is_desert,
                sand_pos,
                rain_intensity: if in_rether { 0.0 } else { self.world.weather.rain_strength },
                reverb_wet,
                reverb_decay_seconds,
            };
        }

        self.audio.update(
            dt,
            self.camera.position,
            horiz_speed,
            self.on_ground,
            is_sprinting,
            block_below,
            self.cached_ambient_ctx,
        );
        self.audio.update_listener(
            self.camera.position,
            self.camera.forward(),
            self.camera.right(),
            self.camera.up(),
        );
    }
}
