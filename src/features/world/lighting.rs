//! Day/night cycle, sun/sky colors, sky exposure checks, occlusion test, and torch/light chunk dirtying.
//! Keeps dynamic light indices (`torches`, `ruststone_lights`) and neighboring subchunks synchronized.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;

use super::chunk::Chunk;
use super::constants::{CHUNK_SIZE_Y, MAX_BLOCK_LIGHT_RADIUS};
use super::dimension::{
    apply_chunk_light_scan, scan_chunk_lights_and_chests, ChunkLightScan, DimensionId,
};
use super::world_state::World;

/// Threshold (world seconds) above which an authoritative time jump snaps immediately (sleep, `/time set`).
pub const TIME_SYNC_SNAP_THRESHOLD: f32 = 10.0;
const TIME_SYNC_BLEND_RATE: f32 = 3.5;

#[derive(Clone, Copy, Debug)]
pub(super) struct TimeSyncSmoother {
    pub(super) target: Option<f32>,
    pub(super) prev_server: Option<f32>,
    pub(super) rate: f32,
    pub(super) since_last_sync: f32,
}

impl Default for TimeSyncSmoother {
    fn default() -> Self {
        Self {
            target: None,
            prev_server: None,
            rate: 1.0,
            since_last_sync: 0.0,
        }
    }
}

/// Signed shortest circular delta from `from` to `to` on `[0, World::DAY_DURATION)`.
#[inline]
pub fn wrapped_time_delta(from: f32, to: f32) -> f32 {
    let half = World::DAY_DURATION * 0.5;
    (to - from + half).rem_euclid(World::DAY_DURATION) - half
}

impl World {
    pub fn advance_time(&mut self, dt: f32) {
        self.time_of_day = (self.time_of_day + dt).rem_euclid(Self::DAY_DURATION);
    }

    pub fn set_authoritative_time(&mut self, time_of_day: f32) {
        if !time_of_day.is_finite() {
            return;
        }
        let t = time_of_day.rem_euclid(Self::DAY_DURATION);
        self.time_of_day = t;
        self.time_smoother = TimeSyncSmoother {
            target: Some(t),
            prev_server: Some(t),
            rate: 1.0,
            since_last_sync: 0.0,
        };
    }

    pub fn apply_server_time_sync(&mut self, server_time: f32) {
        if !server_time.is_finite() {
            return;
        }
        let server_t = server_time.rem_euclid(Self::DAY_DURATION);
        let visual_delta = wrapped_time_delta(self.time_of_day, server_t);
        if self.time_smoother.target.is_none() || visual_delta.abs() > TIME_SYNC_SNAP_THRESHOLD {
            let rate = if self.time_smoother.target.is_none() {
                1.0
            } else {
                self.time_smoother.rate
            };
            self.time_of_day = server_t;
            self.time_smoother = TimeSyncSmoother {
                target: Some(server_t),
                prev_server: Some(server_t),
                rate,
                since_last_sync: 0.0,
            };
            return;
        }

        if let Some(prev) = self.time_smoother.prev_server {
            if self.time_smoother.since_last_sync >= 0.25 {
                let server_delta = wrapped_time_delta(prev, server_t);
                // DLACZEGO: ServerCore popycha czas dokładnie z prędkością 1.0 lub 0.0 (zamrożony cykl);
                // wyliczanie `measured = server_delta / since_last_sync` zawyżało `rate` do 4x po przycince klatki.
                self.time_smoother.rate = if server_delta.abs() < 0.02 { 0.0 } else { 1.0 };
            }
        }
        self.time_smoother.target = Some(server_t);
        self.time_smoother.prev_server = Some(server_t);
        self.time_smoother.since_last_sync = 0.0;
    }

    pub fn tick_client_time(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(0.25);
        self.time_smoother.since_last_sync += dt;
        let rate = self.time_smoother.rate;
        self.time_of_day = (self.time_of_day + dt * rate).rem_euclid(Self::DAY_DURATION);
        if let Some(ref mut target) = self.time_smoother.target {
            *target = (*target + dt * rate).rem_euclid(Self::DAY_DURATION);
            let err = wrapped_time_delta(self.time_of_day, *target);
            let blend = 1.0 - (-dt * TIME_SYNC_BLEND_RATE).exp();
            self.time_of_day = (self.time_of_day + err * blend).rem_euclid(Self::DAY_DURATION);
        }
    }

    #[inline]
    pub fn day_fraction(&self) -> f32 { self.time_of_day / Self::DAY_DURATION }

    #[inline]
    pub fn sun_angle(&self) -> f32 {
        self.day_fraction() * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2
    }

    #[inline]
    pub fn sun_direction(&self) -> Vec3 {
        let a = self.sun_angle();
        Vec3::new(a.cos(), a.sin(), 0.25).normalized()
    }

    #[inline]
    pub fn sunlight_factor_for(&self, dim: DimensionId) -> f32 {
        if dim == DimensionId::Rether {
            return 0.38;
        }
        let t = ((self.sun_angle().sin() + 0.2) / 0.4).clamp(0.0, 1.0);
        let ease = t * t * (3.0 - 2.0 * t);
        self.weather.modulate_daylight(0.08 + 0.92 * ease)
    }

    #[inline]
    pub fn sunlight_factor(&self) -> f32 {
        self.sunlight_factor_for(self.active_dimension)
    }

    #[inline]
    pub fn is_daytime(&self) -> bool {
        self.active_dimension != DimensionId::Rether && self.sunlight_factor() >= 0.5
    }

    pub fn sky_colors_for(&self, dim: DimensionId) -> ([f32; 3], [f32; 3], [f32; 3]) {
        if dim == DimensionId::Rether {
            return (
                [0.16, 0.03, 0.03],
                [0.34, 0.07, 0.04],
                [0.30, 0.06, 0.04],
            );
        }
        let elev = self.sun_angle().sin();
        let day_t = ((elev + 0.25) / 0.50).clamp(0.0, 1.0);
        let day_smooth = day_t * day_t * (3.0 - 2.0 * day_t);
        let sunset_factor = (1.0 - (elev.abs() / 0.28)).max(0.0);
        let sunset_smooth = sunset_factor * sunset_factor;

        let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ];

        let mut final_top = lerp3(lerp3([0.015, 0.025, 0.07], [0.32, 0.54, 0.96], day_smooth), [0.24, 0.28, 0.58], sunset_smooth * 0.7);
        let mut final_bot = lerp3(lerp3([0.05, 0.07, 0.15], [0.72, 0.84, 0.98], day_smooth), [0.98, 0.48, 0.18], sunset_smooth);
        let mut final_fog = lerp3(lerp3([0.04, 0.06, 0.12], [0.72, 0.84, 0.98], day_smooth), [0.92, 0.52, 0.25], sunset_smooth);

        if self.weather.rain_strength > 0.001 {
            let (r, t) = (self.weather.rain_strength, self.weather.thunder_strength);
            final_top = lerp3(final_top, lerp3([0.28, 0.32, 0.38], [0.14, 0.16, 0.20], t), r * 0.75);
            final_bot = lerp3(final_bot, lerp3([0.42, 0.46, 0.52], [0.22, 0.25, 0.30], t), r * 0.85);
            final_fog = lerp3(final_fog, lerp3([0.40, 0.44, 0.50], [0.20, 0.22, 0.27], t), r * 0.90);
        }

        if self.weather.lightning_flash > 0.005 {
            let f = self.weather.lightning_flash;
            let flash_col = [0.95, 0.97, 1.0];
            final_top = lerp3(final_top, flash_col, f * 0.85);
            final_bot = lerp3(final_bot, flash_col, f * 0.95);
            final_fog = lerp3(final_fog, flash_col, f * 0.95);
        }

        (final_top, final_bot, final_fog)
    }

    pub fn sky_colors(&self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        self.sky_colors_for(self.active_dimension)
    }

    pub fn get_highest_block_y(&self, wx: i32, wz: i32) -> i32 {
        let (cx, cz, lx, lz) = World::world_to_chunk(wx, wz);
        if let Some(chunk) = self.chunks.get(&(cx, cz)) {
            for y in (0..CHUNK_SIZE_Y).rev() {
                if chunk.get_local(lx, y, lz) != BlockId::Air {
                    return y;
                }
            }
        }
        0
    }

    pub fn is_exposed_to_sky(&self, pos: IVec3) -> bool {
        self.get_highest_block_y(pos.x, pos.z) <= pos.y
    }

    /// Samples `(sky_light, block_light)` at `pos` using the same heightmap and torch/ruststone
    /// falloff model as chunk meshing (`ChunkNeighborCache::sample_voxel_lights`).
    pub fn sample_block_lights(&self, pos: IVec3) -> (f32, f32) {
        let sky = if self.active_dimension == DimensionId::Rether {
            0.55
        } else {
            let (cx, cz, lx, lz) = World::world_to_chunk(pos.x, pos.z);
            let (mut opaque_h, mut leaf_h) = (0i32, 0i32);
            if let Some(chunk) = self.chunks.get(&(cx, cz)) {
                for y in (0..CHUNK_SIZE_Y).rev() {
                    let b = chunk.get_local(lx, y, lz);
                    if b.is_leaf() && leaf_h == 0 {
                        leaf_h = y + 1;
                    }
                    if b.is_opaque() {
                        opaque_h = y + 1;
                        break;
                    }
                }
            }
            if pos.y >= opaque_h {
                if leaf_h > 0 && pos.y < leaf_h {
                    0.85
                } else {
                    1.0
                }
            } else {
                let depth = (opaque_h - pos.y).max(1);
                if depth >= 8 {
                    0.0
                } else {
                    let factor = 1.0 - (depth as f32 / 8.0);
                    0.35 * factor * factor
                }
            }
        };

        let wx = pos.x as f32 + 0.5;
        let wy = pos.y as f32 + 0.5;
        let wz = pos.z as f32 + 0.5;
        let mut max_l = 0.0f32;
        let eval_light = |source: IVec3, radius: f32, intensity: f32, current_max: f32| -> f32 {
            let dx = wx - (source.x as f32 + 0.5);
            let dy = wy - (source.y as f32 + 0.5);
            let dz = wz - (source.z as f32 + 0.5);
            let d_sq = dx * dx + dy * dy + dz * dz;
            if d_sq < radius * radius {
                let dist = d_sq.sqrt();
                let t = (1.0 - dist / radius).max(0.0);
                let l = t * t * (3.0 - 2.0 * t) * intensity;
                if l > current_max && !self.is_block_light_occluded(source, pos) {
                    return l;
                }
            }
            current_max
        };

        let (cx, cz) = (pos.x >> 4, pos.z >> 4);
        self.spatial_index.for_each_nearby_light(
            cx,
            cz,
            &self.torches,
            &self.ruststone_lights,
            |source, radius, intensity| {
                max_l = eval_light(source, radius, intensity, max_l);
                max_l < 1.0
            },
        );

        (sky, max_l.min(1.0))
    }

    fn is_block_light_occluded(&self, from: IVec3, to: IVec3) -> bool {
        let dx = to.x - from.x;
        let dy = to.y - from.y;
        let dz = to.z - from.z;
        let steps = dx.abs().max(dy.abs()).max(dz.abs());
        if steps <= 1 {
            return false;
        }
        let inv_steps = 1.0 / steps as f32;
        let step_x = dx as f32 * inv_steps;
        let step_y = dy as f32 * inv_steps;
        let step_z = dz as f32 * inv_steps;

        let mut cur_x = from.x as f32 + 0.5;
        let mut cur_y = from.y as f32 + 0.5;
        let mut cur_z = from.z as f32 + 0.5;
        for _ in 1..steps {
            cur_x += step_x;
            cur_y += step_y;
            cur_z += step_z;
            let bp = IVec3::new(
                cur_x.floor() as i32,
                cur_y.floor() as i32,
                cur_z.floor() as i32,
            );
            if self.get_block(bp).is_opaque() {
                return true;
            }
        }
        false
    }

    #[inline]
    pub fn is_view_fully_occluded(&self, camera_pos: Vec3, yaw: f32, pitch: f32) -> bool {
        let eye_block = camera_pos.floor_to_ivec();
        if self.get_block(eye_block).is_opaque() {
            return true;
        }
        let (sin_y, cos_y) = yaw.sin_cos();
        let (sin_p, cos_p) = pitch.sin_cos();
        // DLACZEGO: Match Camera::forward/right/up basis (+X at yaw=0, -Z at yaw=-PI/2, +Y up on +pitch)
        // and require probes to stay in the camera's chunk so walls on a chunk border never cull the adjacent chunk.
        let forward = Vec3::new(cos_y * cos_p, sin_p, sin_y * cos_p);
        let right = Vec3::new(-sin_y, 0.0, cos_y) * 0.85;
        let up = Vec3::new(-cos_y * sin_p, cos_p, -sin_y * sin_p) * 0.55;
        let c = camera_pos + forward * 0.38;
        let cam_chunk = (eye_block.x >> 4, eye_block.z >> 4);

        [
            c,
            c - right + up,
            c + right + up,
            c - right - up,
            c + right - up,
            c - right,
            c + right,
            c - up,
            c + up,
        ]
        .into_iter()
        .all(|p| {
            let bp = p.floor_to_ivec();
            (bp.x >> 4, bp.z >> 4) == cam_chunk && self.get_block(bp).is_opaque()
        })
    }

    #[inline(always)]
    pub fn index_chunk_lights(&mut self, chunk: &Chunk) {
        let scan = scan_chunk_lights_and_chests(chunk);
        self.apply_scanned_chunk_lights(chunk.cx, chunk.cz, scan);
    }

    #[inline(always)]
    pub(crate) fn apply_scanned_chunk_lights(
        &mut self,
        cx: i32,
        cz: i32,
        scan: ChunkLightScan,
    ) {
        apply_chunk_light_scan(
            cx,
            cz,
            scan,
            &mut self.torches,
            &mut self.ruststone_lights,
            &mut self.chest_positions,
            &mut self.spatial_index,
            &mut self.chunks,
        );
    }


    pub(super) fn mark_dirty(&mut self, cx: i32, cz: i32) {
        if let Some(c) = self.chunks.get_mut(&(cx, cz)) { c.dirty = true; }
    }

    pub(super) fn mark_light_affected_chunks_dirty(&mut self, pos: IVec3) {
        let min_cx = pos.x.saturating_sub(MAX_BLOCK_LIGHT_RADIUS) >> 4;
        let max_cx = pos.x.saturating_add(MAX_BLOCK_LIGHT_RADIUS) >> 4;
        let min_cz = pos.z.saturating_sub(MAX_BLOCK_LIGHT_RADIUS) >> 4;
        let max_cz = pos.z.saturating_add(MAX_BLOCK_LIGHT_RADIUS) >> 4;

        for cx in min_cx..=max_cx {
            for cz in min_cz..=max_cz {
                self.mark_dirty(cx, cz);
            }
        }
    }

    pub(super) fn has_nearby_light_source(&self, pos: IVec3) -> bool {
        let mut found = false;
        let (cx, cz) = (pos.x >> 4, pos.z >> 4);
        self.spatial_index.for_each_nearby_light(
            cx,
            cz,
            &self.torches,
            &self.ruststone_lights,
            |source, radius, _| {
                let dx = (pos.x - source.x) as f32;
                let dy = (pos.y - source.y) as f32;
                let dz = (pos.z - source.z) as f32;
                if dx * dx + dy * dy + dz * dz <= radius * radius {
                    found = true;
                    return false;
                }
                true
            },
        );
        found
    }

    pub(super) fn mark_neighbors_dirty(&mut self, cx: i32, cz: i32) {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            self.mark_dirty(cx + dx, cz + dz);
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_client_time_advances_smoothly_between_syncs() {
        let mut world = World::new_client(DimensionId::Overworld);
        world.set_authoritative_time(120.0);

        let dt = 1.0 / 60.0;
        let mut prev = world.time_of_day;
        let mut prev_angle = world.sun_angle();
        for frame in 1..=60 {
            world.tick_client_time(dt);
            assert!(
                world.time_of_day > prev,
                "frame {frame}: time must advance every frame instead of freezing until TimeSync"
            );
            assert!(
                world.sun_angle() > prev_angle,
                "frame {frame}: sun angle must move smoothly every frame"
            );
            prev = world.time_of_day;
            prev_angle = world.sun_angle();
        }
        world.apply_server_time_sync(121.0);
        assert!(
            (world.time_of_day - 121.0).abs() < 0.05,
            "sync packet should land smoothly on ~121.0 without jumping, got {}",
            world.time_of_day
        );
    }

    #[test]
    fn small_drift_blends_gently_instead_of_snapping() {
        let mut world = World::new_client(DimensionId::Overworld);
        world.set_authoritative_time(120.0);
        for _ in 0..60 {
            world.tick_client_time(1.0 / 60.0);
        }
        let before = world.time_of_day;
        world.apply_server_time_sync(121.4);
        assert!(
            (world.time_of_day - before).abs() < 1e-4,
            "small drift must not snap immediately on TimeSync"
        );
        for _ in 0..60 {
            world.tick_client_time(1.0 / 60.0);
        }
        assert!(
            (world.time_of_day - 122.4).abs() < 0.05,
            "drift should converge smoothly over ~1s, got {}",
            world.time_of_day
        );
    }

    #[test]
    fn large_jump_snaps_immediately() {
        let mut world = World::new_client(DimensionId::Overworld);
        world.set_authoritative_time(300.0);
        world.apply_server_time_sync(120.0);
        assert!((world.time_of_day - 120.0).abs() < 1e-4);
    }

    #[test]
    fn wrap_around_midnight_does_not_snap() {
        let mut world = World::new_client(DimensionId::Overworld);
        world.set_authoritative_time(479.5);
        for _ in 0..60 {
            world.tick_client_time(1.0 / 60.0);
        }
        assert!(world.time_of_day < 1.0, "must wrap cleanly past 480.0");
        world.apply_server_time_sync(0.7);
        assert!(
            wrapped_time_delta(world.time_of_day, 0.7).abs() < 0.3,
            "midnight wrap must be treated as small drift, not a 480s jump"
        );
        for _ in 0..60 {
            world.tick_client_time(1.0 / 60.0);
        }
        assert!(wrapped_time_delta(world.time_of_day, 1.7).abs() < 0.05);
    }

    #[test]
    fn paused_daylight_cycle_stops_client_drift() {
        let mut world = World::new_client(DimensionId::Overworld);
        world.set_authoritative_time(200.0);
        for _ in 0..60 {
            world.tick_client_time(1.0 / 60.0);
        }
        world.apply_server_time_sync(200.0);
        assert_eq!(world.time_smoother.rate, 0.0);
        for _ in 0..90 {
            world.tick_client_time(1.0 / 60.0);
        }
        assert!(
            (world.time_of_day - 200.0).abs() < 0.01,
            "frozen world time should settle back to 200.0, got {}",
            world.time_of_day
        );
    }

    #[test]
    fn frame_spike_while_moving_does_not_overshoot_time_rate() {
        let mut world = World::new_client(DimensionId::Overworld);
        world.set_authoritative_time(120.0);
        // Simulate a chunk-load spike (dt clamped to 0.25 inside tick_client_time).
        world.tick_client_time(0.5);
        world.tick_client_time(0.5);
        world.apply_server_time_sync(122.0);
        assert_eq!(world.time_smoother.rate, 1.0);
    }
}
