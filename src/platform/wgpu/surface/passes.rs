//! Direct-to-surface WGPU render passes: multi-slab mega-buffer sync, GPU compute culling/MDI, portals, entities, and HUD.

use std::collections::HashMap;

use crate::app::{GameState, RustCraftApp};
use crate::core::math::{Mat4, Vec3};
use crate::features::blocks::BlockId;
use crate::features::meshing::NUM_SUBCHUNKS;
use crate::features::rendering::chunk_spawn_y_offset;
use crate::features::rendering::software::FrustumPlanes;
use crate::features::world::{DimensionId, PortalRenderView, World};

use super::arena::{ChunkVertexArena, VertexSpan};
use super::cull::GpuFrustumCuller;
use super::entities::{collect_world_entities, EntityGlobals, EntityPassRanges, WgpuEntityBuffers};
use super::pipelines::{
    OverlayUniforms, PortalJellyUniforms, SurfacePipelines, ENTITY_UNIFORM_SLOTS,
    OVERLAY_UNIFORM_SLOTS, UNIFORM_STRIDE,
};
use super::WgpuSurfaceRenderer;
use super::super::render::mat4_cols;
use super::super::types::Globals;

type SlabSpanDraw = (usize, VertexSpan, u32);

#[inline]
fn spawn_y_offset(
    chunk_anim: bool,
    total_time: f32,
    spawn_times: &HashMap<(i32, i32), f32>,
    key: &(i32, i32),
) -> f32 {
    if !chunk_anim || spawn_times.is_empty() {
        return 0.0;
    }
    match spawn_times.get(key) {
        Some(&t) => chunk_spawn_y_offset(true, total_time, t),
        None => 0.0,
    }
}

fn collect_arena_draws(
    arena: &ChunkVertexArena,
    visible_keys: &[(i32, i32)],
    camera: Vec3,
    chunk_anim: bool,
    total_time: f32,
    spawn_times: &HashMap<(i32, i32), f32>,
    all_offsets: &mut Vec<f32>,
    include_opaque_cutout: bool,
) -> (Vec<SlabSpanDraw>, Vec<SlabSpanDraw>, Vec<SlabSpanDraw>) {
    let cam_x_i = camera.x.floor() as i64;
    let cam_z_i = camera.z.floor() as i64;
    let mut sorted: Vec<((i32, i32), i64)> = visible_keys
        .iter()
        .copied()
        .map(|(cx, cz)| {
            let dx = (cx as i64 * 16 + 8) - cam_x_i;
            let dz = (cz as i64 * 16 + 8) - cam_z_i;
            ((cx, cz), dx * dx + dz * dz)
        })
        .collect();
    sorted.sort_unstable_by_key(|&(_, d)| d);

    let mut opaque = Vec::new();
    let mut cutout = Vec::new();
    let mut trans = Vec::new();

    if include_opaque_cutout {
        opaque.reserve(sorted.len());
        cutout.reserve(sorted.len() / 2);
        for &(key, _) in &sorted {
            if let Some((slab_idx, entry)) = arena.get(&key) {
                if entry.opaque.is_empty() && entry.cutout.is_empty() {
                    continue;
                }
                let y_off = spawn_y_offset(chunk_anim, total_time, spawn_times, &key);
                let idx = if y_off == 0.0 {
                    0
                } else {
                    let i = all_offsets.len() as u32;
                    all_offsets.push(y_off);
                    i
                };
                if !entry.opaque.is_empty() {
                    opaque.push((slab_idx, entry.opaque, idx));
                }
                if !entry.cutout.is_empty() {
                    cutout.push((slab_idx, entry.cutout, idx));
                }
            }
        }
    }

    for &(key, _) in sorted.iter().rev() {
        if let Some((slab_idx, entry)) = arena.get(&key) {
            if !entry.transparent.is_empty() {
                let y_off = spawn_y_offset(chunk_anim, total_time, spawn_times, &key);
                let idx = if y_off == 0.0 {
                    0
                } else {
                    let i = all_offsets.len() as u32;
                    all_offsets.push(y_off);
                    i
                };
                trans.push((slab_idx, entry.transparent, idx));
            }
        }
    }

    (opaque, cutout, trans)
}

fn draw_slab_spans<'a>(
    pass: &mut ::wgpu::RenderPass<'a>,
    arena: &'a ChunkVertexArena,
    draws: &[SlabSpanDraw],
    instance_capacity: usize,
) {
    let slabs = arena.slabs();
    let mut bound_slab: Option<usize> = None;
    for &(slab_idx, span, idx) in draws {
        if (idx as usize) >= instance_capacity || slab_idx >= slabs.len() {
            continue;
        }
        if bound_slab != Some(slab_idx) {
            pass.set_vertex_buffer(0, slabs[slab_idx].buffer().slice(..));
            bound_slab = Some(slab_idx);
        }
        pass.draw(
            span.first_vertex..(span.first_vertex + span.vertex_count),
            idx..(idx + 1),
        );
    }
}

fn draw_main_entities<'a>(
    pass: &mut ::wgpu::RenderPass<'a>,
    pipes: &'a SurfacePipelines,
    entity_buffers: &'a WgpuEntityBuffers,
    ent_ranges: &EntityPassRanges,
) {
    pass.set_vertex_buffer(0, entity_buffers.vbo.slice(..));
    pass.set_index_buffer(
        entity_buffers.ibo.slice(..),
        ::wgpu::IndexFormat::Uint32,
    );
    let (s, e) = ent_ranges.opaque_fog;
    if e > s {
        pass.set_pipeline(&pipes.entity_opaque);
        pass.set_bind_group(0, &pipes.entity_bind_group, &[0]);
        pass.draw_indexed(s..e, 0, 0..1);
    }
    let (s, e) = ent_ranges.opaque_nofog;
    if e > s {
        pass.set_pipeline(&pipes.entity_opaque);
        pass.set_bind_group(0, &pipes.entity_bind_group, &[UNIFORM_STRIDE as u32]);
        pass.draw_indexed(s..e, 0, 0..1);
    }
    let (s, e) = ent_ranges.blend_fog;
    if e > s {
        pass.set_pipeline(&pipes.entity_blend);
        pass.set_bind_group(0, &pipes.entity_bind_group, &[0]);
        pass.draw_indexed(s..e, 0, 0..1);
    }
    let (s, e) = ent_ranges.blend_nofog;
    if e > s {
        pass.set_pipeline(&pipes.entity_blend);
        pass.set_bind_group(0, &pipes.entity_bind_group, &[UNIFORM_STRIDE as u32]);
        pass.draw_indexed(s..e, 0, 0..1);
    }
}

impl WgpuSurfaceRenderer {
    pub(super) fn sync_chunks(
        &mut self,
        world: &mut World,
        cam_pos: Vec3,
        frustum: &FrustumPlanes,
        chunk_anim: bool,
        total_time: f32,
    ) {
        let dim_swapped = world.active_dimension != self.last_world_dim;
        if dim_swapped {
            // DLACZEGO: `pending_mesh_keys` belonged to the previous active dimension (now
            // `world.other_dim.chunks`) and `portal_pending_mesh_keys` belonged to the previous
            // portal dimension (now `world.chunks`). Restore `chunk.dirty = true` before
            // cancelling in-flight jobs so newly placed obsidian frames are never dropped.
            for key in self.pending_mesh_keys.drain() {
                if let Some(chunk) = world.other_dim.chunks.get_mut(&key) {
                    chunk.dirty = true;
                }
            }
            for key in self.portal_pending_mesh_keys.drain() {
                if let Some(chunk) = world.chunks.get_mut(&key) {
                    chunk.dirty = true;
                }
            }
            std::mem::swap(&mut self.chunk_arena, &mut self.portal_arena);
            self.chunk_arena.mark_all_dirty();
            self.portal_arena.mark_all_dirty();
            std::mem::swap(&mut self.chunk_spawn_times, &mut self.portal_chunk_spawn_times);
            std::mem::swap(&mut self.gpu_mesh_tris, &mut self.portal_gpu_mesh_tris);
            std::mem::swap(&mut self.mesh_cache, &mut self.portal_mesh_cache);
            std::mem::swap(
                &mut self.synced_unload_version,
                &mut self.portal_synced_unload_version,
            );
            std::mem::swap(
                &mut self.last_world_chunk_count,
                &mut self.last_portal_chunk_count,
            );
            self.async_mesher.invalidate_pending();
            self.total_gpu_mesh_tris = self.gpu_mesh_tris.values().map(|&n| n as usize).sum();
            self.last_world_dim = world.active_dimension;
        }

        if !self.chunk_spawn_times.is_empty() {
            let before = self.chunk_spawn_times.len();
            if !chunk_anim {
                self.chunk_spawn_times.clear();
            } else {
                self.chunk_spawn_times
                    .retain(|_, &mut t| total_time - t < 0.40);
            }
            if self.chunk_spawn_times.len() != before {
                self.chunk_arena.mark_all_dirty();
            }
        }

        if dim_swapped
            || world.chunk_unload_version != self.synced_unload_version
            || world.chunks.len() < self.last_world_chunk_count
            || self.chunk_arena.len() > world.chunks.len()
        {
            self.mesh_cache.retain(|k, _| world.chunks.contains_key(k));
            self.pending_mesh_keys
                .retain(|k| world.chunks.contains_key(k));
            self.chunk_spawn_times
                .retain(|k, _| world.chunks.contains_key(k));
            self.unloaded_keys.clear();
            for &key in self.chunk_arena.keys() {
                if !world.chunks.contains_key(&key) {
                    self.unloaded_keys.push(key);
                }
            }
            for &key in &self.unloaded_keys {
                if let Some(old) = self.gpu_mesh_tris.remove(&key) {
                    self.total_gpu_mesh_tris =
                        self.total_gpu_mesh_tris.saturating_sub(old as usize);
                }
            }
            self.synced_unload_version = world.chunk_unload_version;
        }
        self.last_world_chunk_count = world.chunks.len();

        for (dim, key, tris) in self.async_mesher.drain_completed() {
            if dim == world.active_dimension {
                self.pending_mesh_keys.remove(&key);
                if world.chunks.contains_key(&key) {
                    let is_first =
                        !self.chunk_arena.contains_key(&key) && !self.mesh_cache.contains_key(&key);
                    self.mesh_cache.insert(key, tris);
                    if chunk_anim && is_first {
                        self.chunk_spawn_times.entry(key).or_insert(total_time);
                    }
                }
            } else if dim == world.other_dim.dimension {
                self.portal_pending_mesh_keys.remove(&key);
                if world.other_dim.chunks.contains_key(&key) {
                    self.portal_mesh_cache.insert(key, tris);
                    if chunk_anim {
                        self.portal_chunk_spawn_times.entry(key).or_insert(total_time);
                    }
                }
            }
        }

        let cam_cx = (cam_pos.x / 16.0).floor() as i32;
        let cam_cz = (cam_pos.z / 16.0).floor() as i32;
        self.chunk_arena.refresh_saturation_horizon(cam_cx, cam_cz);
        let sat_limit_sq = self.chunk_arena.saturated_dist_sq;

        const MAX_IN_FLIGHT_MESH_JOBS: usize = 64;
        const MAX_NEW_MESH_JOBS_PER_FRAME: usize = 32;
        const MAX_GPU_STAGED_MESHES: usize = 96;

        let allow_new_unmeshed = self.mesh_cache.len() < MAX_GPU_STAGED_MESHES;
        let job_budget = MAX_IN_FLIGHT_MESH_JOBS
            .saturating_sub(self.pending_mesh_keys.len())
            .min(MAX_NEW_MESH_JOBS_PER_FRAME);

        if job_budget > 0 {
            self.dirty_candidates.clear();
            for (&key, chunk) in &world.chunks {
                if self.pending_mesh_keys.contains(&key) {
                    continue;
                }
                let dx = (key.0 - cam_cx) as i64;
                let dz = (key.1 - cam_cz) as i64;
                let d_sq = dx * dx + dz * dz;
                let is_dirty = chunk.dirty;
                let in_arena = self.chunk_arena.contains_key(&key);
                let needs_initial = !in_arena && !self.mesh_cache.contains_key(&key);
                // When all VRAM slabs are saturated, skip meshing chunks farther than the current
                // eviction horizon; as soon as the player moves closer, `d_sq + 32 < sat_sq` opens!
                if !in_arena && sat_limit_sq.is_some_and(|sat_sq| d_sq + 32 >= sat_sq) {
                    continue;
                }
                if is_dirty || (allow_new_unmeshed && needs_initial) {
                    let tier = if (is_dirty && in_arena) || d_sq <= 9 {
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

        let batch_res = self.chunk_arena.upload_dirty_chunks(
            &self.device,
            &self.queue,
            &mut self.mesh_cache,
            &self.unloaded_keys,
            cam_pos,
            Some(frustum),
            32,
        );
        self.unloaded_keys.clear();
        for ev_key in batch_res.evicted {
            self.chunk_spawn_times.remove(&ev_key);
            if let Some(old) = self.gpu_mesh_tris.remove(&ev_key) {
                self.total_gpu_mesh_tris =
                    self.total_gpu_mesh_tris.saturating_sub(old as usize);
            }
        }
        for (key, tri_count) in batch_res.uploaded {
            match self.gpu_mesh_tris.insert(key, tri_count) {
                Some(old) => {
                    self.total_gpu_mesh_tris = self
                        .total_gpu_mesh_tris
                        .saturating_sub(old as usize)
                        + tri_count as usize;
                }
                None => self.total_gpu_mesh_tris += tri_count as usize,
            }
        }
    }

    fn sync_portal_chunks(
        &mut self,
        world: &mut World,
        portal_views: &[PortalRenderView],
        total_time: f32,
    ) {
        self.portal_visible_keys.clear();

        let mut portal_unloaded = Vec::new();
        let needs_portal_prune = world.other_dim.chunk_unload_version
            != self.portal_synced_unload_version
            || world.other_dim.chunks.len() < self.last_portal_chunk_count
            || self.portal_arena.len() > world.other_dim.chunks.len();
        if needs_portal_prune {
            self.portal_mesh_cache
                .retain(|k, _| world.other_dim.chunks.contains_key(k));
            self.portal_pending_mesh_keys
                .retain(|k| world.other_dim.chunks.contains_key(k));
            self.portal_chunk_spawn_times
                .retain(|k, _| world.other_dim.chunks.contains_key(k));
            for &key in self.portal_arena.keys() {
                if !world.other_dim.chunks.contains_key(&key) {
                    portal_unloaded.push(key);
                }
            }
            for &key in &portal_unloaded {
                self.portal_gpu_mesh_tris.remove(&key);
            }
            self.portal_synced_unload_version = world.other_dim.chunk_unload_version;
        }
        self.last_portal_chunk_count = world.other_dim.chunks.len();

        if portal_views.is_empty() {
            if !portal_unloaded.is_empty() || !self.portal_mesh_cache.is_empty() {
                let batch_res = self.portal_arena.upload_dirty_chunks(
                    &self.device,
                    &self.queue,
                    &mut self.portal_mesh_cache,
                    &portal_unloaded,
                    Vec3::new(0.0, 0.0, 0.0),
                    None,
                    4,
                );
                for ev_key in batch_res.evicted {
                    self.portal_gpu_mesh_tris.remove(&ev_key);
                    self.portal_chunk_spawn_times.remove(&ev_key);
                }
                for (key, tri_count) in batch_res.uploaded {
                    self.portal_gpu_mesh_tris.insert(key, tri_count);
                    self.portal_chunk_spawn_times.entry(key).or_insert(total_time);
                }
            }
            return;
        }

        let portal_cam = portal_views[0].virtual_camera_pos;
        let mut seen_visible = std::collections::HashSet::new();
        for pv in portal_views.iter().take(2) {
            let p_cx = (pv.virtual_camera_pos.x / 16.0).floor() as i32;
            let p_cz = (pv.virtual_camera_pos.z / 16.0).floor() as i32;
            for &key in world.other_dim.chunks.keys() {
                let dx = key.0 - p_cx;
                let dz = key.1 - p_cz;
                if dx * dx + dz * dz <= 36 && seen_visible.insert(key) {
                    self.portal_visible_keys.push(key);
                }
            }
        }

        let p_cx0 = (portal_cam.x / 16.0).floor() as i32;
        let p_cz0 = (portal_cam.z / 16.0).floor() as i32;
        let mut to_submit: Vec<(u8, i64, (i32, i32))> = Vec::new();
        for &key in &self.portal_visible_keys {
            if self.portal_pending_mesh_keys.contains(&key) {
                continue;
            }
            let Some(chunk) = world.other_dim.chunks.get(&key) else {
                continue;
            };
            let in_arena = self.portal_arena.contains_key(&key);
            let missing = !in_arena && !self.portal_mesh_cache.contains_key(&key);
            // DLACZEGO: Re-mesh dirty chunks in `other_dim` as well as missing ones so obsidian
            // frame edits or neighbor arrivals never leave stale geometry in `portal_arena`.
            if chunk.dirty || missing {
                let dx = (key.0 - p_cx0) as i64;
                let dz = (key.1 - p_cz0) as i64;
                let d_sq = dx * dx + dz * dz;
                let tier = if chunk.dirty && in_arena { 0u8 } else { 1u8 };
                to_submit.push((tier, d_sq, key));
            }
        }
        to_submit.sort_unstable_by_key(|&(tier, d_sq, _)| (tier, d_sq));
        for (_, _, key) in to_submit.into_iter().take(16) {
            if let Some(chunk) = world.other_dim.chunks.get_mut(&key) {
                chunk.dirty = false;
            }
            if let Some(job) = world.create_other_dim_mesh_job(key) {
                if self.async_mesher.submit_job(job) {
                    self.portal_pending_mesh_keys.insert(key);
                } else if let Some(chunk) = world.other_dim.chunks.get_mut(&key) {
                    chunk.dirty = true;
                }
            }
        }

        let batch_res = self.portal_arena.upload_dirty_chunks(
            &self.device,
            &self.queue,
            &mut self.portal_mesh_cache,
            &portal_unloaded,
            portal_cam,
            None,
            12,
        );
        for ev_key in batch_res.evicted {
            self.portal_gpu_mesh_tris.remove(&ev_key);
            self.portal_chunk_spawn_times.remove(&ev_key);
        }
        for (key, tri_count) in batch_res.uploaded {
            self.portal_gpu_mesh_tris.insert(key, tri_count);
            self.portal_chunk_spawn_times.entry(key).or_insert(total_time);
        }
    }

    pub(super) fn render_3d_scene_and_hud(
        &mut self,
        app: &mut RustCraftApp,
        surface_view: &::wgpu::TextureView,
        pre_hud_thumbnail_tex: Option<&::wgpu::Texture>,
    ) {
        let is_menu_backdrop = !matches!(app.state, GameState::Playing);
        let cam = if is_menu_backdrop {
            app.camera.clone()
        } else {
            app.last_effective_camera.clone()
        };

        let aspect = self.surface_width as f32 / self.surface_height.max(1) as f32;
        let proj = app.camera.projection_matrix(aspect);
        let view_proj = proj.mul(&cam.view_matrix());
        let inv_view_proj = view_proj.sky_ray_matrix();
        let chunk_anim = app.settings.chunk_anim;

        let frustum = FrustumPlanes::from_view_proj(&view_proj);
        self.sync_chunks(
            &mut app.world,
            cam.position,
            &frustum,
            chunk_anim,
            app.total_time,
        );

        let is_occluded = app
            .world
            .is_view_fully_occluded(cam.position, cam.yaw, cam.pitch);
        let (cam_cx, cam_cz, _, _) = World::world_to_chunk(
            cam.position.x.floor() as i32,
            cam.position.z.floor() as i32,
        );
        self.visible_keys.clear();
        if is_occluded {
            if self.chunk_arena.contains_key(&(cam_cx, cam_cz)) {
                self.visible_keys.push((cam_cx, cam_cz));
            }
        } else {
            for &key in self.chunk_arena.keys() {
                if frustum.chunk_visible(key) {
                    self.visible_keys.push(key);
                }
            }
        }

        let portal_views = app
            .renderer
            .collect_portal_views(&app.world, &cam, &proj, &view_proj);
        self.sync_portal_chunks(&mut app.world, &portal_views, app.total_time);

        let (sky_top, sky_bottom, fog_col) = app.world.sky_colors();
        let daylight = app.world.sunlight_factor();
        let sun_dir = app.world.sun_direction();
        let moon_dir = -sun_dir;
        let is_rether = app.world.active_dimension == DimensionId::Rether;
        let fog_enabled = app.settings.fog;
        let max_fog = if fog_enabled {
            (app.settings.render_distance as f32 * 16.0).max(32.0)
        } else {
            0.0
        };
        let brightness = app.settings.brightness;

        let globals = Globals {
            view_proj: mat4_cols(&view_proj),
            inv_view_proj: mat4_cols(&inv_view_proj),
            camera_position: [cam.position.x, cam.position.y, cam.position.z, 1.0],
            camera_pitch: [cam.pitch, if fog_enabled { 1.0 } else { 0.0 }, max_fog, daylight],
            sky_top: [sky_top[0], sky_top[1], sky_top[2], app.world.day_fraction()],
            sky_bot: [
                sky_bottom[0],
                sky_bottom[1],
                sky_bottom[2],
                if is_rether { 1.0 } else { 0.0 },
            ],
            fog_color: [fog_col[0], fog_col[1], fog_col[2], brightness],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, 0.0],
            moon_dir: [moon_dir.x, moon_dir.y, moon_dir.z, 0.0],
            clip_plane: [0.0, 0.0, 0.0, 1.0],
        };
        self.queue
            .write_buffer(&self.pipes.globals_buffer, 0, bytemuck::bytes_of(&globals));

        self.upload_hud_buffer(app.pixel_buffer(), app.width as u32, app.height as u32);

        let mut all_offsets = Vec::with_capacity(64);
        all_offsets.push(0.0);

        let gpu_cull_active = self.has_mdi;
        if gpu_cull_active {
            let slab_count = self.chunk_arena.slabs().len();
            while self.cullers.len() < slab_count {
                self.cullers
                    .push(GpuFrustumCuller::new(&self.device, self.has_mdi_count));
            }
            for (s_idx, slab) in self.chunk_arena.slabs_mut().iter_mut().enumerate() {
                self.cullers[s_idx].sync_metadata(
                    &self.device,
                    &self.queue,
                    &slab.entries,
                    slab.dirty_meta,
                    chunk_anim,
                    app.total_time,
                    &self.chunk_spawn_times,
                    &mut all_offsets,
                );
                slab.dirty_meta = false;
            }
        }

        let (opaque_draws, cutout_draws, trans_draws) = collect_arena_draws(
            &self.chunk_arena,
            &self.visible_keys,
            cam.position,
            chunk_anim,
            app.total_time,
            &self.chunk_spawn_times,
            &mut all_offsets,
            !gpu_cull_active,
        );

        let mut portal_draw_sets = Vec::with_capacity(portal_views.len().min(2));
        for (p_idx, pv) in portal_views.iter().take(2).enumerate() {
            let vp_mat = Mat4 {
                m: [
                    pv.virtual_view_proj[0][0], pv.virtual_view_proj[0][1], pv.virtual_view_proj[0][2], pv.virtual_view_proj[0][3],
                    pv.virtual_view_proj[1][0], pv.virtual_view_proj[1][1], pv.virtual_view_proj[1][2], pv.virtual_view_proj[1][3],
                    pv.virtual_view_proj[2][0], pv.virtual_view_proj[2][1], pv.virtual_view_proj[2][2], pv.virtual_view_proj[2][3],
                    pv.virtual_view_proj[3][0], pv.virtual_view_proj[3][1], pv.virtual_view_proj[3][2], pv.virtual_view_proj[3][3],
                ],
            };
            let p_globals = Globals {
                view_proj: pv.virtual_view_proj,
                inv_view_proj: mat4_cols(&vp_mat.sky_ray_matrix()),
                camera_position: [pv.virtual_camera_pos.x, pv.virtual_camera_pos.y, pv.virtual_camera_pos.z, 1.0],
                camera_pitch: [cam.pitch, if fog_enabled { 1.0 } else { 0.0 }, max_fog, pv.dst_daylight],
                sky_top: [pv.dst_sky_colors.0[0], pv.dst_sky_colors.0[1], pv.dst_sky_colors.0[2], app.world.day_fraction()],
                sky_bot: [pv.dst_sky_colors.1[0], pv.dst_sky_colors.1[1], pv.dst_sky_colors.1[2], if pv.dst_is_rether { 1.0 } else { 0.0 }],
                fog_color: [pv.dst_sky_colors.2[0], pv.dst_sky_colors.2[1], pv.dst_sky_colors.2[2], brightness],
                sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, 0.0],
                moon_dir: [moon_dir.x, moon_dir.y, moon_dir.z, 0.0],
                clip_plane: pv.clip_plane,
            };
            self.queue.write_buffer(&self.pipes.portal_globals_buffers[p_idx], 0, bytemuck::bytes_of(&p_globals));
            let q = pv.quad_verts;
            let quad_verts: [[f32; 3]; 6] = [
                [q[0].x, q[0].y, q[0].z], [q[1].x, q[1].y, q[1].z], [q[2].x, q[2].y, q[2].z],
                [q[0].x, q[0].y, q[0].z], [q[2].x, q[2].y, q[2].z], [q[3].x, q[3].y, q[3].z],
            ];
            self.queue.write_buffer(&self.pipes.portal_quad_buffers[p_idx], 0, bytemuck::cast_slice(&quad_verts));
            let draws = collect_arena_draws(
                &self.portal_arena,
                &self.portal_visible_keys,
                pv.virtual_camera_pos,
                chunk_anim,
                app.total_time,
                &self.portal_chunk_spawn_times,
                &mut all_offsets,
                true,
            );
            portal_draw_sets.push((p_idx, draws));
        }

        if all_offsets.len() > self.instance_capacity {
            self.instance_capacity = all_offsets.len().next_power_of_two();
            self.pipes.instance_buffer = self.device.create_buffer(&::wgpu::BufferDescriptor {
                label: Some("RustCraft surface chunk instances"),
                size: (self.instance_capacity * size_of::<f32>()) as u64,
                usage: ::wgpu::BufferUsages::VERTEX | ::wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        self.queue
            .write_buffer(&self.pipes.instance_buffer, 0, bytemuck::cast_slice(&all_offsets));

        let ent_ranges = collect_world_entities(
            &mut self.entity_batch,
            &mut self.skin_cache,
            &self.queue,
            app,
            &cam,
            daylight,
            brightness,
            fog_col,
            is_occluded,
            is_menu_backdrop,
            &portal_views,
        );
        self.entity_buffers
            .upload(&self.device, &self.queue, &self.entity_batch);

        let mut ent_uni_bytes = [0u8; UNIFORM_STRIDE * ENTITY_UNIFORM_SLOTS];
        let write_ent_slot = |buf: &mut [u8], slot: usize, val: &EntityGlobals| {
            let off = slot * UNIFORM_STRIDE;
            buf[off..off + size_of::<EntityGlobals>()].copy_from_slice(bytemuck::bytes_of(val));
        };
        write_ent_slot(
            &mut ent_uni_bytes,
            0,
            &EntityGlobals {
                view_proj: mat4_cols(&view_proj),
                camera_fog: [cam.position.x, cam.position.y, cam.position.z, max_fog],
                fog_color: [fog_col[0], fog_col[1], fog_col[2], if fog_enabled { 1.0 } else { 0.0 }],
                clip_plane: [0.0, 0.0, 0.0, 1.0],
            },
        );
        write_ent_slot(
            &mut ent_uni_bytes,
            1,
            &EntityGlobals {
                view_proj: mat4_cols(&view_proj),
                camera_fog: [cam.position.x, cam.position.y, cam.position.z, 0.0],
                fog_color: [fog_col[0], fog_col[1], fog_col[2], 0.0],
                clip_plane: [0.0, 0.0, 0.0, 1.0],
            },
        );
        let hand_proj = Mat4::perspective(68.0_f32.to_radians(), aspect, 0.01, 20.0);
        let hand_vp = hand_proj.mul(&cam.view_matrix());
        write_ent_slot(
            &mut ent_uni_bytes,
            2,
            &EntityGlobals {
                view_proj: mat4_cols(&hand_vp),
                camera_fog: [cam.position.x, cam.position.y, cam.position.z, 0.0],
                fog_color: [0.0; 4],
                clip_plane: [0.0, 0.0, 0.0, 1.0],
            },
        );
        for (p_idx, pv) in portal_views.iter().take(2).enumerate() {
            write_ent_slot(
                &mut ent_uni_bytes,
                3 + p_idx,
                &EntityGlobals {
                    view_proj: pv.virtual_view_proj,
                    camera_fog: [pv.virtual_camera_pos.x, pv.virtual_camera_pos.y, pv.virtual_camera_pos.z, max_fog],
                    fog_color: [pv.dst_sky_colors.2[0], pv.dst_sky_colors.2[1], pv.dst_sky_colors.2[2], if fog_enabled { 1.0 } else { 0.0 }],
                    clip_plane: pv.clip_plane,
                },
            );
        }
        self.queue
            .write_buffer(&self.pipes.entity_uniform_buffer, 0, &ent_uni_bytes);

        let block_at_cam = app.world.get_block(app.camera.position.floor_to_ivec());
        let is_lava = block_at_cam == BlockId::Lava;
        let is_underwater = !is_lava
            && app.settings.underwater_fx
            && matches!(block_at_cam, BlockId::Water | BlockId::Kelp | BlockId::Seagrass);
        let is_burning = !is_lava && app.player.fire_timer > 0.0;
        let damage_alpha = if app.damage_tilt_timer > 0.0 {
            (app.damage_tilt_timer / 0.4) * 0.35
        } else {
            0.0
        };
        let low_hp = app.player.gamemode.takes_damage()
            && app.player.health <= 2.0
            && app.player.health > 0.0;
        let tint = app.biome_filter_tint;
        let do_env_fx = is_underwater || is_lava || is_burning;
        let do_dmg_fx = damage_alpha > 0.001 || low_hp;
        let do_biome_dark = tint[0] < 0.997 || tint[1] < 0.997 || tint[2] < 0.997;
        let do_biome_bright = tint[0] > 1.003 || tint[1] > 1.003 || tint[2] > 1.003;

        let mut ov_bytes = [0u8; UNIFORM_STRIDE * OVERLAY_UNIFORM_SLOTS];
        let write_ov_slot = |buf: &mut [u8], slot: usize, val: &OverlayUniforms| {
            let off = slot * UNIFORM_STRIDE;
            buf[off..off + size_of::<OverlayUniforms>()].copy_from_slice(bytemuck::bytes_of(val));
        };
        write_ov_slot(
            &mut ov_bytes,
            0,
            &OverlayUniforms {
                params0: [
                    if is_underwater { 1.0 } else { 0.0 },
                    if is_lava { 1.0 } else { 0.0 },
                    if is_burning { 1.0 } else { 0.0 },
                    app.total_time,
                ],
                params1: [0.0, 0.0, self.surface_width as f32, self.surface_height as f32],
                biome_color: [1.0; 4],
                hud_flags: [0; 4],
            },
        );
        write_ov_slot(
            &mut ov_bytes,
            1,
            &OverlayUniforms {
                params0: [0.0, 0.0, 0.0, app.total_time],
                params1: [
                    damage_alpha,
                    if low_hp { 1.0 } else { 0.0 },
                    self.surface_width as f32,
                    self.surface_height as f32,
                ],
                biome_color: [1.0; 4],
                hud_flags: [0; 4],
            },
        );
        write_ov_slot(
            &mut ov_bytes,
            2,
            &OverlayUniforms {
                params0: [0.0; 4],
                params1: [0.0; 4],
                biome_color: [tint[0].clamp(0.0, 1.0), tint[1].clamp(0.0, 1.0), tint[2].clamp(0.0, 1.0), 1.0],
                hud_flags: [0; 4],
            },
        );
        write_ov_slot(
            &mut ov_bytes,
            3,
            &OverlayUniforms {
                params0: [0.0; 4],
                params1: [0.0; 4],
                biome_color: [(tint[0] - 1.0).clamp(0.0, 1.0), (tint[1] - 1.0).clamp(0.0, 1.0), (tint[2] - 1.0).clamp(0.0, 1.0), 1.0],
                hud_flags: [0; 4],
            },
        );
        write_ov_slot(
            &mut ov_bytes,
            4,
            &OverlayUniforms {
                params0: [0.0; 4],
                params1: [0.0; 4],
                biome_color: [1.0; 4],
                hud_flags: [0, 0, 0, 0],
            },
        );
        self.queue
            .write_buffer(&self.pipes.overlay_uniform_buffer, 0, &ov_bytes);

        let has_portals = !portal_draw_sets.is_empty();
        if has_portals {
            let portal_jelly_uniforms = PortalJellyUniforms {
                view_proj: mat4_cols(&view_proj),
                params: [
                    app.total_time,
                    self.surface_width as f32,
                    self.surface_height as f32,
                    if !app.settings.portal_fx {
                        -1.0
                    } else if portal_views[0].dst_is_rether {
                        1.0
                    } else {
                        0.0
                    },
                ],
            };
            self.queue.write_buffer(
                &self.pipes.portal_jelly_uniform_buffer,
                0,
                bytemuck::bytes_of(&portal_jelly_uniforms),
            );
            self.ensure_portal_rt();
        }

        let mut encoder = self
            .device
            .create_command_encoder(&::wgpu::CommandEncoderDescriptor {
                label: Some("RustCraft direct surface frame"),
            });

        // Compute Pass: GPU Frustum Culling per VRAM slab -> Indirect Draw Commands
        let mut active_slab_count = 0u32;
        if gpu_cull_active {
            for (s_idx, slab) in self.chunk_arena.slabs().iter().enumerate() {
                let count = slab.entries.len() as u32;
                if count > 0 {
                    active_slab_count += 1;
                    self.cullers[s_idx].dispatch(
                        &self.queue,
                        &mut encoder,
                        &view_proj,
                        count,
                        is_occluded,
                        cam_cx,
                        cam_cz,
                    );
                }
            }
        }

        // Pass 1: 3D World + Portals + World Entities
        {
            let mut pass = encoder.begin_render_pass(&::wgpu::RenderPassDescriptor {
                label: Some("RustCraft surface world pass"),
                color_attachments: &[Some(::wgpu::RenderPassColorAttachment {
                    view: surface_view,
                    resolve_target: None,
                    ops: ::wgpu::Operations {
                        load: ::wgpu::LoadOp::Clear(::wgpu::Color {
                            r: fog_col[0] as f64,
                            g: fog_col[1] as f64,
                            b: fog_col[2] as f64,
                            a: 1.0,
                        }),
                        store: ::wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(::wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(::wgpu::Operations {
                        load: ::wgpu::LoadOp::Clear(1.0),
                        store: ::wgpu::StoreOp::Store,
                    }),
                    stencil_ops: Some(::wgpu::Operations {
                        load: ::wgpu::LoadOp::Clear(0),
                        store: ::wgpu::StoreOp::Store,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            pass.set_vertex_buffer(1, self.pipes.instance_buffer.slice(..));
            pass.set_bind_group(0, &self.pipes.world_bind_group, &[]);

            if gpu_cull_active {
                if active_slab_count > 0 {
                    pass.set_pipeline(&self.pipes.world_opaque);
                    for (s_idx, slab) in self.chunk_arena.slabs().iter().enumerate() {
                        let count = slab.entries.len() as u32;
                        if count == 0 {
                            continue;
                        }
                        pass.set_vertex_buffer(0, slab.buffer().slice(..));
                        let culler = &self.cullers[s_idx];
                        if culler.use_indirect_count {
                            pass.multi_draw_indirect_count(
                                &culler.opaque_cmds,
                                0,
                                &culler.draw_counts,
                                0,
                                count,
                            );
                        } else {
                            pass.multi_draw_indirect(&culler.opaque_cmds, 0, count);
                        }
                    }

                    pass.set_pipeline(&self.pipes.world_cutout);
                    for (s_idx, slab) in self.chunk_arena.slabs().iter().enumerate() {
                        let count = slab.entries.len() as u32;
                        if count == 0 {
                            continue;
                        }
                        pass.set_vertex_buffer(0, slab.buffer().slice(..));
                        let culler = &self.cullers[s_idx];
                        if culler.use_indirect_count {
                            pass.multi_draw_indirect_count(
                                &culler.cutout_cmds,
                                0,
                                &culler.draw_counts,
                                4,
                                count,
                            );
                        } else {
                            pass.multi_draw_indirect(&culler.cutout_cmds, 0, count);
                        }
                    }
                }
            } else {
                pass.set_pipeline(&self.pipes.world_opaque);
                draw_slab_spans(&mut pass, &self.chunk_arena, &opaque_draws, self.instance_capacity);
                pass.set_pipeline(&self.pipes.world_cutout);
                draw_slab_spans(&mut pass, &self.chunk_arena, &cutout_draws, self.instance_capacity);
            }

            pass.set_pipeline(&self.pipes.world_sky);
            pass.set_bind_group(0, &self.pipes.world_bind_group, &[]);
            pass.draw(0..3, 0..1);

            if !trans_draws.is_empty() {
                pass.set_pipeline(&self.pipes.world_trans);
                pass.set_vertex_buffer(1, self.pipes.instance_buffer.slice(..));
                draw_slab_spans(&mut pass, &self.chunk_arena, &trans_draws, self.instance_capacity);
            }

            if !has_portals && !self.entity_batch.indices.is_empty() {
                draw_main_entities(&mut pass, &self.pipes, &self.entity_buffers, &ent_ranges);
            }
        }

        // Seamless wobbly/blurry gelatinous portal passes (only when portals are visible)
        if has_portals {
            if let Some(portal_rt) = self.portal_rt.as_ref() {
                for (p_idx, (p_opaque, p_cutout, p_trans)) in portal_draw_sets {
                    let p_fog = portal_views[p_idx].dst_sky_colors.2;
                    {
                        let mut ppass = encoder.begin_render_pass(&::wgpu::RenderPassDescriptor {
                            label: Some("RustCraft surface portal offscreen pass"),
                            color_attachments: &[Some(::wgpu::RenderPassColorAttachment {
                                view: &portal_rt.color_view,
                                resolve_target: None,
                                ops: ::wgpu::Operations {
                                    load: ::wgpu::LoadOp::Clear(::wgpu::Color {
                                        r: p_fog[0] as f64,
                                        g: p_fog[1] as f64,
                                        b: p_fog[2] as f64,
                                        a: 1.0,
                                    }),
                                    store: ::wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: Some(::wgpu::RenderPassDepthStencilAttachment {
                                view: &portal_rt.depth_view,
                                depth_ops: Some(::wgpu::Operations {
                                    load: ::wgpu::LoadOp::Clear(1.0),
                                    store: ::wgpu::StoreOp::Store,
                                }),
                                stencil_ops: None,
                            }),
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });

                        ppass.set_pipeline(&self.pipes.world_opaque);
                        ppass.set_bind_group(0, &self.pipes.portal_bind_groups[p_idx], &[]);
                        ppass.set_vertex_buffer(1, self.pipes.instance_buffer.slice(..));
                        draw_slab_spans(
                            &mut ppass,
                            &self.portal_arena,
                            &p_opaque,
                            self.instance_capacity,
                        );

                        let (pe_s, pe_e) = ent_ranges.portal_entities[p_idx];
                        if pe_e > pe_s {
                            ppass.set_pipeline(&self.pipes.entity_opaque);
                            ppass.set_bind_group(
                                0,
                                &self.pipes.entity_bind_group,
                                &[((3 + p_idx) * UNIFORM_STRIDE) as u32],
                            );
                            ppass.set_vertex_buffer(0, self.entity_buffers.vbo.slice(..));
                            ppass.set_index_buffer(
                                self.entity_buffers.ibo.slice(..),
                                ::wgpu::IndexFormat::Uint32,
                            );
                            ppass.draw_indexed(pe_s..pe_e, 0, 0..1);
                        }

                        ppass.set_pipeline(&self.pipes.world_cutout);
                        ppass.set_bind_group(0, &self.pipes.portal_bind_groups[p_idx], &[]);
                        ppass.set_vertex_buffer(1, self.pipes.instance_buffer.slice(..));
                        draw_slab_spans(
                            &mut ppass,
                            &self.portal_arena,
                            &p_cutout,
                            self.instance_capacity,
                        );

                        ppass.set_pipeline(&self.pipes.world_sky);
                        ppass.set_bind_group(0, &self.pipes.portal_bind_groups[p_idx], &[]);
                        ppass.draw(0..3, 0..1);

                        if !p_trans.is_empty() {
                            ppass.set_pipeline(&self.pipes.world_trans);
                            ppass.set_vertex_buffer(1, self.pipes.instance_buffer.slice(..));
                            draw_slab_spans(
                                &mut ppass,
                                &self.portal_arena,
                                &p_trans,
                                self.instance_capacity,
                            );
                        }
                    }

                    {
                        let mut cpass = encoder.begin_render_pass(&::wgpu::RenderPassDescriptor {
                            label: Some("RustCraft surface portal jelly composite"),
                            color_attachments: &[Some(::wgpu::RenderPassColorAttachment {
                                view: surface_view,
                                resolve_target: None,
                                ops: ::wgpu::Operations {
                                    load: ::wgpu::LoadOp::Load,
                                    store: ::wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: Some(::wgpu::RenderPassDepthStencilAttachment {
                                view: &self.depth_view,
                                depth_ops: Some(::wgpu::Operations {
                                    load: ::wgpu::LoadOp::Load,
                                    store: ::wgpu::StoreOp::Store,
                                }),
                                stencil_ops: None,
                            }),
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        cpass.set_pipeline(&self.pipes.portal_jelly);
                        cpass.set_bind_group(0, &portal_rt.jelly_bind_group, &[]);
                        cpass.set_vertex_buffer(0, self.pipes.portal_quad_buffers[p_idx].slice(..));
                        cpass.draw(0..6, 0..1);
                    }
                }
            }

            if !self.entity_batch.indices.is_empty() {
                let mut epass = encoder.begin_render_pass(&::wgpu::RenderPassDescriptor {
                    label: Some("RustCraft surface main entities post-portal pass"),
                    color_attachments: &[Some(::wgpu::RenderPassColorAttachment {
                        view: surface_view,
                        resolve_target: None,
                        ops: ::wgpu::Operations {
                            load: ::wgpu::LoadOp::Load,
                            store: ::wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(::wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(::wgpu::Operations {
                            load: ::wgpu::LoadOp::Load,
                            store: ::wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                draw_main_entities(&mut epass, &self.pipes, &self.entity_buffers, &ent_ranges);
            }
        }

        // Pass 2: 1st-person hand
        let (hs, he) = ent_ranges.hand;
        if he > hs {
            let mut pass = encoder.begin_render_pass(&::wgpu::RenderPassDescriptor {
                label: Some("RustCraft surface hand pass"),
                color_attachments: &[Some(::wgpu::RenderPassColorAttachment {
                    view: surface_view,
                    resolve_target: None,
                    ops: ::wgpu::Operations {
                        load: ::wgpu::LoadOp::Load,
                        store: ::wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(::wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(::wgpu::Operations {
                        load: ::wgpu::LoadOp::Clear(1.0),
                        store: ::wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipes.entity_opaque);
            pass.set_bind_group(0, &self.pipes.entity_bind_group, &[(2 * UNIFORM_STRIDE) as u32]);
            pass.set_vertex_buffer(0, self.entity_buffers.vbo.slice(..));
            pass.set_index_buffer(self.entity_buffers.ibo.slice(..), ::wgpu::IndexFormat::Uint32);
            pass.draw_indexed(hs..he, 0, 0..1);
        }

        // Pass 3: Post-FX, Biome Tint, and 2D HUD overlay
        {
            let mut pass = encoder.begin_render_pass(&::wgpu::RenderPassDescriptor {
                label: Some("RustCraft surface postfx pass"),
                color_attachments: &[Some(::wgpu::RenderPassColorAttachment {
                    view: surface_view,
                    resolve_target: None,
                    ops: ::wgpu::Operations {
                        load: ::wgpu::LoadOp::Load,
                        store: ::wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if do_env_fx {
                pass.set_pipeline(&self.pipes.postfx);
                pass.set_bind_group(0, &self.overlay_bind_group, &[0]);
                pass.draw(0..3, 0..1);
            }
            if do_biome_dark {
                pass.set_pipeline(&self.pipes.biome_darken);
                pass.set_bind_group(0, &self.overlay_bind_group, &[(2 * UNIFORM_STRIDE) as u32]);
                pass.draw(0..3, 0..1);
            }
            if do_biome_bright {
                pass.set_pipeline(&self.pipes.biome_brighten);
                pass.set_bind_group(0, &self.overlay_bind_group, &[(3 * UNIFORM_STRIDE) as u32]);
                pass.draw(0..3, 0..1);
            }
            if do_dmg_fx {
                pass.set_pipeline(&self.pipes.postfx);
                pass.set_bind_group(0, &self.overlay_bind_group, &[UNIFORM_STRIDE as u32]);
                pass.draw(0..3, 0..1);
            }
            if pre_hud_thumbnail_tex.is_none() {
                pass.set_pipeline(&self.pipes.hud_alpha);
                pass.set_bind_group(0, &self.overlay_bind_group, &[(4 * UNIFORM_STRIDE) as u32]);
                pass.draw(0..3, 0..1);
            }
        }

        self.queue.submit(Some(encoder.finish()));

        // On-demand clean 3D save thumbnail capture (before HUD / Pause Menu is drawn on top!)
        if let Some(thumb_tex) = pre_hud_thumbnail_tex {
            app.thumbnail_capture_requested = false;
            if let Some(px) = super::capture::readback_texture_xrgb(
                &self.device,
                &self.queue,
                thumb_tex,
                self.surface_width,
                self.surface_height,
                self.surface_config.format,
            ) {
                app.last_clean_thumbnail = Some(crate::world::storage::capture_thumbnail(
                    &px,
                    self.surface_width as usize,
                    self.surface_height as usize,
                ));
            }
            let mut hud_enc =
                self.device
                    .create_command_encoder(&::wgpu::CommandEncoderDescriptor {
                        label: Some("RustCraft surface post-thumb HUD pass"),
                    });
            {
                let mut pass = hud_enc.begin_render_pass(&::wgpu::RenderPassDescriptor {
                    label: Some("RustCraft surface HUD pass"),
                    color_attachments: &[Some(::wgpu::RenderPassColorAttachment {
                        view: surface_view,
                        resolve_target: None,
                        ops: ::wgpu::Operations {
                            load: ::wgpu::LoadOp::Load,
                            store: ::wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                pass.set_pipeline(&self.pipes.hud_alpha);
                pass.set_bind_group(0, &self.overlay_bind_group, &[(4 * UNIFORM_STRIDE) as u32]);
                pass.draw(0..3, 0..1);
            }
            self.queue.submit(Some(hud_enc.finish()));
        }

        let mut visible_tris = 0usize;
        let mut visible_chunks = 0u32;
        for k in &self.visible_keys {
            if let Some(&n) = self.gpu_mesh_tris.get(k) {
                visible_tris += n as usize;
                visible_chunks += 1;
            }
        }
        app.renderer.last_draw_calls = if gpu_cull_active {
            active_slab_count * 2 + trans_draws.len() as u32
        } else {
            visible_chunks
        };
        app.renderer.last_triangles_rendered =
            visible_tris as u32 + (self.entity_batch.indices.len() / 3) as u32;
        app.renderer.last_triangles_culled =
            self.total_gpu_mesh_tris.saturating_sub(visible_tris) as u32;
        app.renderer.last_subchunks_rendered = (self.visible_keys.len() * NUM_SUBCHUNKS) as u32;
        app.renderer.last_subchunks_culled = (app
            .world
            .chunks
            .len()
            .saturating_sub(self.visible_keys.len())
            * NUM_SUBCHUNKS) as u32;
    }

    pub(super) fn render_2d_only(
        &mut self,
        app: &RustCraftApp,
        surface_view: &::wgpu::TextureView,
    ) {
        self.upload_hud_buffer(app.pixel_buffer(), app.width as u32, app.height as u32);
        let ov = OverlayUniforms {
            params0: [0.0; 4],
            params1: [0.0; 4],
            biome_color: [1.0; 4],
            hud_flags: [1, 0, 0, 0],
        };
        self.queue.write_buffer(
            &self.pipes.overlay_uniform_buffer,
            (4 * UNIFORM_STRIDE) as u64,
            bytemuck::bytes_of(&ov),
        );

        let mut encoder = self
            .device
            .create_command_encoder(&::wgpu::CommandEncoderDescriptor {
                label: Some("RustCraft surface 2D frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&::wgpu::RenderPassDescriptor {
                label: Some("RustCraft surface 2D pass"),
                color_attachments: &[Some(::wgpu::RenderPassColorAttachment {
                    view: surface_view,
                    resolve_target: None,
                    ops: ::wgpu::Operations {
                        load: ::wgpu::LoadOp::Clear(::wgpu::Color::BLACK),
                        store: ::wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipes.hud_opaque);
            pass.set_bind_group(0, &self.overlay_bind_group, &[(4 * UNIFORM_STRIDE) as u32]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit(Some(encoder.finish()));
    }
}
