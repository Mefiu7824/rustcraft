//! World chunk mesh scheduling, 6-plane frustum culling, GPU/CPU dispatch, and tile-parallel terrain rasterization.
//! Zero platform `#[cfg]`; delegates parallel dispatch to `platform::threading` and GPU to `GpuBridge`.

use crate::core::math::Mat4;
use crate::features::entities::mob::Mob;
use crate::features::meshing::{NUM_SUBCHUNKS, SUBCHUNK_SIZE};
use crate::features::player::Camera;
use crate::features::rendering::atlas::TextureId;
use crate::features::rendering::chunk_spawn_y_offset;
use crate::features::world::{DimensionId, CHUNK_SIZE_X, CHUNK_SIZE_Z, World};
use crate::platform::threading;

use super::clip::{clip_near_ao, orient_screen_triangle, project_to_screen_ao, to_clip_ao};
use super::portal::{populate_portal_mob_tris, populate_portal_player_tris};
use super::raster::raster_screen_triangle_ao_tile;
use super::types::{Renderer, ScreenTriangle, TILE_HEIGHT};

/// Six Gribb-Hartmann clip-space frustum planes extracted once per frame from `view_proj`.
#[derive(Clone, Copy)]
pub struct FrustumPlanes {
    planes: [[f32; 4]; 6],
}

impl FrustumPlanes {
    #[inline]
    pub fn from_view_proj(vp: &Mat4) -> Self {
        let m = &vp.m;
        // DLACZEGO: Column-major Mat4 rows are [m[r], m[4+r], m[8+r], m[12+r]];
        // OpenGL clip space satisfies -w <= x,y,z <= w, so each inward half-space is row3 ± row_i >= 0.
        Self {
            planes: [
                [m[3] + m[0], m[7] + m[4], m[11] + m[8], m[15] + m[12]], // Left
                [m[3] - m[0], m[7] - m[4], m[11] - m[8], m[15] - m[12]], // Right
                [m[3] + m[1], m[7] + m[5], m[11] + m[9], m[15] + m[13]], // Bottom
                [m[3] - m[1], m[7] - m[5], m[11] - m[9], m[15] - m[13]], // Top
                [m[3] + m[2], m[7] + m[6], m[11] + m[10], m[15] + m[14]], // Near
                [m[3] - m[2], m[7] - m[6], m[11] - m[10], m[15] - m[14]], // Far
            ],
        }
    }

    #[inline]
    pub(super) fn aabb_visible(
        &self,
        min_x: f32,
        max_x: f32,
        min_y: f32,
        max_y: f32,
        min_z: f32,
        max_z: f32,
    ) -> bool {
        for p in &self.planes {
            let px = if p[0] >= 0.0 { max_x } else { min_x };
            let py = if p[1] >= 0.0 { max_y } else { min_y };
            let pz = if p[2] >= 0.0 { max_z } else { min_z };
            if p[0] * px + p[1] * py + p[2] * pz + p[3] < 0.0 {
                return false;
            }
        }
        true
    }

    #[inline]
    pub fn chunk_visible(&self, key: (i32, i32)) -> bool {
        let min_x = key.0 as f32 * CHUNK_SIZE_X as f32;
        let min_z = key.1 as f32 * CHUNK_SIZE_Z as f32;
        self.aabb_visible(
            min_x,
            min_x + CHUNK_SIZE_X as f32,
            -16.0,
            66.0,
            min_z,
            min_z + CHUNK_SIZE_Z as f32,
        )
    }
}

impl Renderer {
    pub fn render_frame(&mut self, world: &mut World, camera: &Camera) {
        self.render_frame_with_portal_mobs(world, camera, &[]);
    }

    pub fn render_frame_with_portal_mobs(
        &mut self,
        world: &mut World,
        camera: &Camera,
        portal_mobs: &[Mob],
    ) {
        self.render_frame_with_portal_entities(world, camera, portal_mobs, &[]);
    }

    pub fn render_frame_with_portal_entities(
        &mut self,
        world: &mut World,
        camera: &Camera,
        portal_mobs: &[Mob],
        portal_players: &[&crate::features::net::RemotePlayer],
    ) {
        let (sky_top, sky_bottom, fog_col) = world.sky_colors();
        let daylight = world.sunlight_factor();
        self.current_daylight = daylight;
        self.current_fog_color = fog_col;

        let aspect = self.width as f32 / self.height as f32;
        let view = camera.view_matrix();
        let proj = camera.projection_matrix(aspect);
        let view_proj = proj.mul(&view);
        let gpu_active = self.gpu.is_active();

        if !gpu_active {
            self.clear_sky(camera.pitch, sky_top, sky_bottom);
            if world.active_dimension == DimensionId::Overworld {
                self.draw_celestials(camera, &view_proj, world.day_fraction());
            }
        }

        // Only sweep renderer caches when chunks were actually unloaded or the active dimension changed.
        let needs_prune = world.chunk_unload_version != self.synced_unload_version
            || world.chunks.len() < self.last_world_chunk_count
            || world.active_dimension != self.last_world_dim;
        if needs_prune {
            self.mesh_cache.retain(|k, _| world.chunks.contains_key(k));
            self.pending_mesh_keys.retain(|k| world.chunks.contains_key(k));
            self.chunk_spawn_times.retain(|k, _| world.chunks.contains_key(k));
            if gpu_active {
                let unloaded = &mut self.unloaded_gpu_keys;
                let total_tris = &mut self.total_gpu_mesh_tris;
                self.gpu_mesh_tris.retain(|k, &mut tris| {
                    if world.chunks.contains_key(k) {
                        true
                    } else {
                        *total_tris = total_tris.saturating_sub(tris as usize);
                        unloaded.push(*k);
                        false
                    }
                });
            }
            self.synced_unload_version = world.chunk_unload_version;
            self.last_world_dim = world.active_dimension;
        }
        self.last_world_chunk_count = world.chunks.len();

        // Keep `chunk_spawn_times` restricted strictly to chunks currently mid-animation (< 0.40s).
        if !self.chunk_spawn_times.is_empty() {
            if !self.chunk_anim {
                self.chunk_spawn_times.clear();
            } else {
                let now = self.total_time;
                self.chunk_spawn_times.retain(|_, &mut t| now - t < 0.40);
            }
        }

        // 1. Drain completed meshes from background threads
        for (dim, key, mesh) in self.async_mesher.drain_completed() {
            if dim == world.active_dimension {
                self.pending_mesh_keys.remove(&key);
                if world.chunks.contains_key(&key) {
                    let is_first_mesh = !self.mesh_cache.contains_key(&key)
                        && (!gpu_active || !self.gpu_mesh_tris.contains_key(&key));
                    if self.chunk_anim && is_first_mesh {
                        self.chunk_spawn_times.insert(key, self.total_time);
                    }
                    self.mesh_cache.insert(key, mesh);
                }
            } else if dim == world.other_dim.dimension {
                self.portal_pending_mesh_keys.remove(&key);
                if world.other_dim.chunks.contains_key(&key) {
                    let is_first_mesh = !self.portal_mesh_cache.contains_key(&key)
                        && (!gpu_active || !self.portal_gpu_mesh_tris.contains_key(&key));
                    if self.chunk_anim && is_first_mesh {
                        self.portal_chunk_spawn_times.insert(key, self.total_time);
                    }
                    self.portal_mesh_cache.insert(key, mesh);
                }
            }
        }

        // 2. Submit background meshing jobs with bounded in-flight & staging caps, nearest-first.
        // DLACZEGO: At render distance 32-64+, thousands of chunks stream in at once; capping
        // in-flight jobs + staged CPU meshes prevents multi-GB RAM spikes and main-thread stalls.
        const MAX_IN_FLIGHT_MESH_JOBS: usize = 48;
        const MAX_NEW_MESH_JOBS_PER_FRAME: usize = 24;
        const MAX_GPU_STAGED_MESHES: usize = 64;

        let allow_new_unmeshed = !gpu_active || self.mesh_cache.len() < MAX_GPU_STAGED_MESHES;
        let job_budget = MAX_IN_FLIGHT_MESH_JOBS
            .saturating_sub(self.pending_mesh_keys.len())
            .min(MAX_NEW_MESH_JOBS_PER_FRAME);

        let frustum = FrustumPlanes::from_view_proj(&view_proj);
        if job_budget > 0 {
            let (cam_cx, cam_cz, _, _) = World::world_to_chunk(
                camera.position.x.floor() as i32,
                camera.position.z.floor() as i32,
            );
            self.dirty_candidates.clear();
            for (&key, chunk) in &world.chunks {
                if self.pending_mesh_keys.contains(&key) {
                    continue;
                }
                let is_dirty = chunk.dirty;
                let in_ready = if gpu_active {
                    self.gpu_mesh_tris.contains_key(&key)
                } else {
                    self.mesh_cache.contains_key(&key)
                };
                let is_unmeshed = !in_ready && !self.mesh_cache.contains_key(&key);
                if is_dirty || (allow_new_unmeshed && is_unmeshed) {
                    let dx = (key.0 - cam_cx) as i64;
                    let dz = (key.1 - cam_cz) as i64;
                    let d_sq = dx * dx + dz * dz;
                    let tier = if (is_dirty && in_ready) || d_sq <= 9 {
                        0u8
                    } else if frustum.chunk_visible(key) {
                        1u8
                    } else {
                        2u8
                    };
                    self.dirty_candidates.push((tier, d_sq, key));
                }
            }

            if self.dirty_candidates.len() > job_budget {
                self.dirty_candidates
                    .select_nth_unstable_by_key(job_budget, |&(tier, dist_sq, _)| {
                        (tier, dist_sq)
                    });
                self.dirty_candidates.truncate(job_budget);
            }
            self.dirty_candidates
                .sort_unstable_by_key(|&(tier, dist_sq, _)| (tier, dist_sq));

            for &(_, _, key) in &self.dirty_candidates {
                if let Some(chunk) = world.chunks.get_mut(&key) {
                    chunk.dirty = false;
                }
                if let Some(job) = world.create_mesh_job(key) {
                    if self.async_mesher.submit_job(job) {
                        self.pending_mesh_keys.insert(key);
                    } else if let Some(chunk) = world.chunks.get_mut(&key) {
                        chunk.dirty = true;
                    }
                }
            }
        }

        let portal_views = self.collect_portal_views(world, camera, &proj, &view_proj);
        self.last_portal_views = portal_views.clone();
        if !portal_views.is_empty() {
            self.prepare_other_dim_meshes(world, &portal_views);
            populate_portal_mob_tris(&portal_views, portal_mobs, &mut self.portal_mob_tris);
            populate_portal_player_tris(&portal_views, portal_players, &mut self.portal_mob_tris);
        } else {
            self.prune_other_dim_caches_if_needed(world);
            self.portal_mob_tris[0].clear();
            self.portal_mob_tris[1].clear();
        }

        if gpu_active {
            let is_occluded =
                world.is_view_fully_occluded(camera.position, camera.yaw, camera.pitch);
            self.visible_keys.clear();
            if is_occluded {
                let (cam_cx, cam_cz, _, _) = World::world_to_chunk(
                    camera.position.x.floor() as i32,
                    camera.position.z.floor() as i32,
                );
                if world.chunks.contains_key(&(cam_cx, cam_cz)) {
                    self.visible_keys.push((cam_cx, cam_cz));
                }
            } else {
                for &key in world.chunks.keys() {
                    if frustum.chunk_visible(key) {
                        self.visible_keys.push(key);
                    }
                }
            }

            if let Some(gpu_res) = self.gpu.render_world(
                &mut self.mesh_cache,
                &self.unloaded_gpu_keys,
                &self.visible_keys,
                &view_proj,
                camera.position,
                camera.pitch,
                self.render_distance,
                self.fog_enabled,
                self.chunk_anim,
                self.total_time,
                &self.chunk_spawn_times,
                daylight,
                self.brightness,
                world.day_fraction(),
                world.sun_direction(),
                (sky_top, sky_bottom, fog_col),
                world.active_dimension == DimensionId::Rether,
                &portal_views,
                &mut self.portal_mesh_cache,
                &self.portal_unloaded_gpu_keys,
                &self.portal_visible_keys,
                &self.portal_chunk_spawn_times,
                &self.portal_mob_tris,
                &mut self.color_buffer,
                &mut self.depth_buffer,
            ) {
                self.unloaded_gpu_keys.clear();
                self.portal_unloaded_gpu_keys.clear();

                for (key, tri_count) in gpu_res.uploaded_main {
                    match self.gpu_mesh_tris.insert(key, tri_count) {
                        Some(old) => {
                            self.total_gpu_mesh_tris = self
                                .total_gpu_mesh_tris
                                .saturating_sub(old as usize)
                                + tri_count as usize;
                        }
                        None => {
                            self.total_gpu_mesh_tris += tri_count as usize;
                        }
                    }
                }
                for (key, tri_count) in gpu_res.uploaded_portal {
                    self.portal_gpu_mesh_tris.insert(key, tri_count);
                }

                let total_mesh_tris = self.total_gpu_mesh_tris;
                let mut visible_mesh_tris: usize = 0;
                let mut visible_meshed_chunks: usize = 0;
                for k in &self.visible_keys {
                    if let Some(&n) = self.gpu_mesh_tris.get(k) {
                        visible_mesh_tris += n as usize;
                        visible_meshed_chunks += 1;
                    }
                }
                self.last_draw_calls = visible_meshed_chunks as u32;
                self.last_triangles_rendered = visible_mesh_tris as u32;
                self.last_triangles_culled =
                    total_mesh_tris.saturating_sub(visible_mesh_tris) as u32;
                self.last_subchunks_rendered =
                    (self.visible_keys.len() * NUM_SUBCHUNKS) as u32;
                self.last_subchunks_culled = (world
                    .chunks
                    .len()
                    .saturating_sub(self.visible_keys.len())
                    * NUM_SUBCHUNKS) as u32;

                // DLACZEGO: Mirror VulkanContext's 2-slot async readback schedule (`frame_index == 0`
                // reads current slot synchronously, `frame_index == 1` keeps frame 0, `>= 2` reads prev slot).
                let current_slot = self.gpu_frame_index % 2;
                let prev_slot = (self.gpu_frame_index + 1) % 2;
                if self.gpu_frame_index > 1 {
                    self.active_overlay_view = self.gpu_slot_views[prev_slot].clone();
                }
                self.gpu_slot_views[current_slot] = Some((camera.clone(), view_proj));
                if self.gpu_frame_index == 0 {
                    self.active_overlay_view = self.gpu_slot_views[current_slot].clone();
                }
                self.gpu_frame_index += 1;
                return;
            }
        }

        self.active_overlay_view = Some((camera.clone(), view_proj));

        self.loaded_keys.clear();
        self.loaded_keys.extend(world.chunks.keys().copied());

        let mut visible: Vec<(i32, i32)> =
            threading::parallel_filter_map(&self.loaded_keys, |&key| {
                frustum.chunk_visible(key).then_some(key)
            });

        let cam_x = camera.position.x - CHUNK_SIZE_X as f32 * 0.5;
        let cam_z = camera.position.z - CHUNK_SIZE_Z as f32 * 0.5;

        let is_occluded = world.is_view_fully_occluded(camera.position, camera.yaw, camera.pitch);
        if is_occluded {
            let (cam_cx, cam_cz, _, _) = World::world_to_chunk(
                camera.position.x.floor() as i32,
                camera.position.z.floor() as i32,
            );
            visible.retain(|&k| k == (cam_cx, cam_cz));
        }

        visible.sort_unstable_by_key(|a| {
            let dx_a = a.0 as f32 * CHUNK_SIZE_X as f32 - cam_x;
            let dz_a = a.1 as f32 * CHUNK_SIZE_Z as f32 - cam_z;
            (dx_a * dx_a + dz_a * dz_a).to_bits()
        });

        let width = self.width;
        let height = self.height;
        let mesh_cache = &self.mesh_cache;
        let chunk_spawn_times = &self.chunk_spawn_times;
        let current_time = self.total_time;
        let chunk_anim = self.chunk_anim;

        let process_chunk = |key: &(i32, i32)| {
            let mut local_opaque = Vec::with_capacity(256);
            let mut local_transparent = Vec::with_capacity(64);

            let y_offset = if chunk_anim && !chunk_spawn_times.is_empty() {
                chunk_spawn_times
                    .get(key)
                    .map_or(0.0, |&t| chunk_spawn_y_offset(true, current_time, t))
            } else {
                0.0
            };

            let chunk_vp = if y_offset != 0.0 {
                view_proj.mul(&Mat4::translation(0.0, y_offset, 0.0))
            } else {
                view_proj
            };

            if let Some(tris) = mesh_cache.get(key) {
                for tri in tris {
                    let c0 = to_clip_ao(tri.v0, &chunk_vp);
                    let c1 = to_clip_ao(tri.v1, &chunk_vp);
                    let c2 = to_clip_ao(tri.v2, &chunk_vp);

                    let (clipped, clipped_len) = clip_near_ao(&[c0, c1, c2]);
                    if clipped_len < 3 {
                        continue;
                    }

                    let is_transparent =
                        matches!(tri.texture, TextureId::Water | TextureId::Glass);

                    for i in 1..clipped_len - 1 {
                        let sa = project_to_screen_ao(&clipped[0], width, height);
                        let sb = project_to_screen_ao(&clipped[i], width, height);
                        let sc = project_to_screen_ao(&clipped[i + 1], width, height);

                        let Some((sa, sb, sc, _)) =
                            orient_screen_triangle(sa, sb, sc, tri.texture)
                        else {
                            continue;
                        };

                        let min_y = sa.y.min(sb.y).min(sc.y).floor() as i32;
                        let max_y = sa.y.max(sb.y).max(sc.y).ceil() as i32;

                        if min_y >= height as i32 || max_y < 0 {
                            continue;
                        }

                        let stri = ScreenTriangle {
                            sa,
                            sb,
                            sc,
                            texture: tri.texture,
                            min_y,
                            max_y,
                        };

                        if is_transparent {
                            local_transparent.push(stri);
                        } else {
                            local_opaque.push(stri);
                        }
                    }
                }
            }
            (local_opaque, local_transparent)
        };

        threading::parallel_map_unzip_flatten(
            &visible,
            &mut self.opaque_tris_buf,
            &mut self.transparent_tris_buf,
            process_chunk,
        );

        self.last_draw_calls = visible.len() as u32;
        self.last_triangles_rendered =
            (self.opaque_tris_buf.len() + self.transparent_tris_buf.len()) as u32;
        let total_mesh_tris: usize = self
            .loaded_keys
            .iter()
            .filter_map(|k| self.mesh_cache.get(k))
            .map(|v| v.len())
            .sum();
        self.last_triangles_culled =
            total_mesh_tris.saturating_sub(self.last_triangles_rendered as usize) as u32;
        self.last_subchunks_rendered = (visible.len() * NUM_SUBCHUNKS) as u32;
        self.last_subchunks_culled =
            (self.loaded_keys.len().saturating_sub(visible.len()) * NUM_SUBCHUNKS) as u32;

        let textures = &self.textures;
        let opaque_slice = self.opaque_tris_buf.as_slice();
        let transparent_slice = self.transparent_tris_buf.as_slice();

        let fog_dist = if self.fog_enabled {
            (self.render_distance as f32 * 16.0).max(32.0)
        } else {
            0.0
        };
        let daylight = self.current_daylight;
        let fog_color = self.current_fog_color;
        let brightness = self.brightness;

        threading::parallel_for_two_chunks_mut(
            &mut self.color_buffer,
            &mut self.depth_buffer,
            width * TILE_HEIGHT,
            |tile_idx, c_slice, d_slice| {
                let tile_y_start = tile_idx * TILE_HEIGHT;
                let tile_y_end = (tile_y_start + TILE_HEIGHT).min(height);

                for stri in opaque_slice {
                    if stri.max_y < tile_y_start as i32 || stri.min_y >= tile_y_end as i32 {
                        continue;
                    }
                    raster_screen_triangle_ao_tile(
                        stri.sa,
                        stri.sb,
                        stri.sc,
                        stri.texture,
                        0.0,
                        width,
                        tile_y_start,
                        tile_y_end,
                        c_slice,
                        d_slice,
                        textures,
                        fog_dist,
                        daylight,
                        fog_color,
                        brightness,
                    );
                }

                for stri in transparent_slice.iter().rev() {
                    if stri.max_y < tile_y_start as i32 || stri.min_y >= tile_y_end as i32 {
                        continue;
                    }
                    raster_screen_triangle_ao_tile(
                        stri.sa,
                        stri.sb,
                        stri.sc,
                        stri.texture,
                        0.0,
                        width,
                        tile_y_start,
                        tile_y_end,
                        c_slice,
                        d_slice,
                        textures,
                        fog_dist,
                        daylight,
                        fog_color,
                        brightness,
                    );
                }
            },
        );

        self.render_software_portals(&portal_views, &view_proj, camera.pitch);
    }

    pub fn chunk_visible(key: (i32, i32), view_proj: &Mat4) -> bool {
        FrustumPlanes::from_view_proj(view_proj).chunk_visible(key)
    }

    pub fn subchunk_visible(cx: i32, sub_y: usize, cz: i32, view_proj: &Mat4) -> bool {
        let min_x = cx as f32 * CHUNK_SIZE_X as f32;
        let min_y = (sub_y as i32 * SUBCHUNK_SIZE) as f32 - 14.0;
        let min_z = cz as f32 * CHUNK_SIZE_Z as f32;
        let max_x = min_x + CHUNK_SIZE_X as f32;
        let max_y = (sub_y as i32 * SUBCHUNK_SIZE + SUBCHUNK_SIZE) as f32;
        let max_z = min_z + CHUNK_SIZE_Z as f32;
        FrustumPlanes::from_view_proj(view_proj)
            .aabb_visible(min_x, max_x, min_y, max_y, min_z, max_z)
    }
}
