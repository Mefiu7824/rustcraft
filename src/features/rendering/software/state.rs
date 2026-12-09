//! Renderer initialization, resize, texture refresh, sky clear, and `RenderBackend` trait implementation.
//! Uses `platform::{capabilities, gpu_bridge, threading}` for zero platform `#[cfg]`.

use std::collections::{HashMap, HashSet};

use crate::core::math::{Mat4, Vec3};
use crate::features::meshing::{AsyncMesher, Triangle};
use crate::features::player::Camera;
use crate::features::rendering::atlas::TextureAtlas;
use crate::features::rendering::traits::RenderBackend;
use crate::features::world::{DimensionId, World};
use crate::platform::gpu_bridge::GpuBridge;
use crate::platform::{capabilities, threading};

use super::clip::pack_color;
use super::types::{Renderer, TILE_HEIGHT};

impl Renderer {
    pub fn new(width: usize, height: usize) -> Self {
        threading::init_global_thread_pool();

        Renderer {
            width,
            height,
            color_buffer: vec![0; width * height],
            depth_buffer: vec![f32::INFINITY; width * height],
            mesh_cache: HashMap::new(),
            gpu_mesh_tris: HashMap::new(),
            total_gpu_mesh_tris: 0,
            synced_unload_version: 0,
            last_world_chunk_count: 0,
            last_world_dim: DimensionId::Overworld,
            unloaded_gpu_keys: Vec::new(),
            dirty_candidates: Vec::with_capacity(256),
            chunk_spawn_times: HashMap::new(),
            total_time: 0.0,
            chunk_anim: true,
            portal_fx: true,
            selected_block: 1,
            textures: {
                crate::log_info!("RENDERER", "Generating procedural texture atlas (70+ textures)...");
                let tex = TextureAtlas::generate();
                crate::log_info!("RENDERER", "Texture atlas generated successfully.");
                tex
            },
            gpu: GpuBridge::none(),
            external_gpu_info: None,
            loaded_keys: Vec::with_capacity(128),
            visible_keys: Vec::with_capacity(128),
            portal_mesh_cache: HashMap::new(),
            portal_gpu_mesh_tris: HashMap::new(),
            portal_synced_unload_version: 0,
            last_portal_chunk_count: 0,
            portal_unloaded_gpu_keys: Vec::new(),
            portal_chunk_spawn_times: HashMap::new(),
            portal_pending_mesh_keys: HashSet::new(),
            portal_visible_keys: Vec::with_capacity(64),
            portal_mask: vec![0; width * height],
            portal_quad_depth: vec![f32::INFINITY; width * height],
            portal_fx_scratch: Vec::new(),
            portal_mob_tris: [Vec::with_capacity(512), Vec::with_capacity(512)],
            last_portal_views: Vec::new(),
            opaque_tris_buf: Vec::with_capacity(16384),
            transparent_tris_buf: Vec::with_capacity(4096),
            particles: Vec::new(),
            fog_enabled: true,
            render_distance: 6,
            brightness: 0.50,
            current_daylight: 1.0,
            current_fog_color: [0.75, 0.85, 1.0],
            entity_light_override: None,
            last_draw_calls: 0,
            last_triangles_rendered: 0,
            last_triangles_culled: 0,
            last_subchunks_rendered: 0,
            last_subchunks_culled: 0,
            async_mesher: if capabilities().uses_hardware_gxm {
                AsyncMesher::disabled()
            } else {
                AsyncMesher::new()
            },
            pending_mesh_keys: HashSet::new(),
            textures_version: 0,
            mesh_cache_version: 0,
            gpu_slot_views: [None, None],
            gpu_frame_index: 0,
            active_overlay_view: None,
        }
    }

    #[inline(always)]
    pub fn mesh_cache_triangles_count(&self) -> usize {
        if self.gpu.is_active() {
            self.total_gpu_mesh_tris
        } else {
            self.mesh_cache.values().map(|v| v.len()).sum()
        }
    }

    #[inline(always)]
    pub fn mesh_cache_len(&self) -> usize {
        if self.gpu.is_active() {
            self.gpu_mesh_tris.len()
        } else {
            self.mesh_cache.len()
        }
    }

    /// Actual CPU RAM used by staged/software chunk meshes and lightweight GPU mesh metadata.
    #[inline(always)]
    pub fn cpu_mesh_cache_bytes(&self) -> usize {
        let staged_tris: usize = self.mesh_cache.values().map(|v| v.capacity()).sum::<usize>()
            + self
                .portal_mesh_cache
                .values()
                .map(|v| v.capacity())
                .sum::<usize>();
        let gpu_meta_bytes = (self.gpu_mesh_tris.len() + self.portal_gpu_mesh_tris.len()) * 24;
        staged_tris * size_of::<Triangle>() + gpu_meta_bytes
    }

    #[inline(always)]
    pub fn pending_mesh_count(&self) -> usize {
        self.pending_mesh_keys.len()
    }

    #[inline(always)]
    pub fn mesh_cache_version(&self) -> u64 {
        self.mesh_cache_version
    }

    #[inline(always)]
    pub fn last_render_telemetry(&self) -> (u32, u32, u32, u32, u32) {
        (
            self.last_draw_calls,
            self.last_triangles_rendered,
            self.last_triangles_culled,
            self.last_subchunks_rendered,
            self.last_subchunks_culled,
        )
    }

    pub fn new_vulkan(width: usize, height: usize) -> Result<Self, String> {
        let mut renderer = Self::new(width, height);
        renderer.gpu = GpuBridge::new_vulkan(width, height, &renderer.textures)?;
        Ok(renderer)
    }

    pub fn new_opengl(width: usize, height: usize) -> Result<Self, String> {
        let mut renderer = Self::new(width, height);
        renderer.gpu = GpuBridge::new_opengl(width, height, &renderer.textures)?;
        Ok(renderer)
    }

    /// Initializes the offscreen WGPU fallback backend on an existing software `Renderer`.
    pub fn enable_offscreen_gpu(&mut self, renderer_choice: &str) -> Result<(), String> {
        self.gpu = match renderer_choice {
            "opengl" => GpuBridge::new_opengl(self.width, self.height, &self.textures)?,
            _ => GpuBridge::new_vulkan(self.width, self.height, &self.textures)?,
        };
        Ok(())
    }

    pub fn set_frame_telemetry(
        &mut self,
        draw_calls: u32,
        tris_rendered: u32,
        tris_culled: u32,
        subchunks_rendered: u32,
        subchunks_culled: u32,
    ) {
        self.last_draw_calls = draw_calls;
        self.last_triangles_rendered = tris_rendered;
        self.last_triangles_culled = tris_culled;
        self.last_subchunks_rendered = subchunks_rendered;
        self.last_subchunks_culled = subchunks_culled;
    }

    pub fn backend_name(&self) -> &'static str {
        if let Some(name) = self.gpu.backend_name() {
            return name;
        }
        if let Some((name, _, _, _)) = &self.external_gpu_info {
            return name;
        }
        let caps = capabilities();
        if caps.is_vita {
            "vita_gxm"
        } else if caps.is_android {
            "android_software"
        } else if caps.is_xbox360 {
            "xenon_framebuffer"
        } else {
            "software"
        }
    }

    pub fn renderer_info(&self) -> (String, String, String) {
        if let Some((name, driver, ver)) = self.gpu.gpu_info() {
            return (ver.to_string(), name.to_string(), driver.to_string());
        }
        if let Some((_, api_name, gpu_name, driver_name)) = &self.external_gpu_info {
            return (api_name.clone(), gpu_name.clone(), driver_name.clone());
        }
        let caps = capabilities();
        if caps.is_vita {
            (
                "Hardware GXM (Shader Patcher)".to_string(),
                "Sony PlayStation Vita (SGX543MP4+)".to_string(),
                "SCE GXM / CDRAM Triple Buffer".to_string(),
            )
        } else if caps.is_android {
            (
                "Software Rasterizer (Android NDK)".to_string(),
                "ANativeWindow / ARM NEON SIMD".to_string(),
                format!("Rayon ({} threads)", threading::active_raster_threads()),
            )
        } else if caps.is_xbox360 {
            (
                "Direct Linear VRAM Framebuffer (720p HD)".to_string(),
                "Microsoft Xbox 360 (Xenon 3.2GHz PowerPC / ATI Xenos)".to_string(),
                "libxenon Homebrew API / double-buffered scanout".to_string(),
            )
        } else if caps.is_wasm {
            (
                "Software Rasterizer".to_string(),
                "WebAssembly / HTML5 Canvas".to_string(),
                "Canvas 2D Context".to_string(),
            )
        } else {
            (
                "Software Rasterizer".to_string(),
                "CPU Multi-threaded SIMD".to_string(),
                format!("Rayon ({} threads)", threading::active_raster_threads()),
            )
        }
    }

    pub fn pixel_buffer(&self) -> &[u32] {
        &self.color_buffer
    }

    pub fn pixel_buffer_mut(&mut self) -> &mut [u32] {
        &mut self.color_buffer
    }

    /// Resizes internal color and depth buffers to new resolution dimensions.
    pub fn resize(&mut self, width: usize, height: usize) {
        let size_changed = width != 0 && height != 0 && (self.width != width || self.height != height);
        self.width = width;
        self.height = height;
        self.color_buffer.resize(width * height, 0);
        self.depth_buffer.resize(width * height, f32::INFINITY);
        self.portal_mask.resize(width * height, 0);
        self.portal_quad_depth.resize(width * height, f32::INFINITY);
        self.gpu.resize(width, height);
        if size_changed {
            self.gpu_slot_views = [None, None];
            self.gpu_frame_index = 0;
            self.active_overlay_view = None;
        }
    }

    /// Returns the `(Camera, view_proj)` matching the pixels currently stored in `color_buffer`/`depth_buffer`.
    /// // DLACZEGO: WGPU async readback copies frame `N-1` from the double-buffered ring; software
    /// // overlays (chest lids, mobs, items) must project with that frame's view so they stay anchored.
    pub fn active_overlay_camera_and_vp(
        &self,
        fallback_cam: &Camera,
        fallback_vp: &Mat4,
    ) -> (Camera, Mat4) {
        self.active_overlay_view
            .clone()
            .unwrap_or_else(|| (fallback_cam.clone(), *fallback_vp))
    }

    pub fn update_textures(&mut self, fancy_leaves: bool) {
        self.textures = TextureAtlas::generate_with_fancy(fancy_leaves);
        self.textures_version = self.textures_version.wrapping_add(1);
        self.gpu.update_textures(&self.textures);
    }

    pub fn clear_mesh_cache(&mut self) {
        let count = self.mesh_cache.len()
            + self.portal_mesh_cache.len()
            + self.gpu_mesh_tris.len()
            + self.portal_gpu_mesh_tris.len();
        self.mesh_cache.clear();
        self.gpu_mesh_tris.clear();
        self.total_gpu_mesh_tris = 0;
        self.unloaded_gpu_keys.clear();
        self.last_world_chunk_count = 0;
        self.pending_mesh_keys.clear();
        self.portal_mesh_cache.clear();
        self.portal_gpu_mesh_tris.clear();
        self.portal_unloaded_gpu_keys.clear();
        self.last_portal_chunk_count = 0;
        self.portal_pending_mesh_keys.clear();
        self.portal_chunk_spawn_times.clear();
        self.async_mesher.invalidate_pending();
        self.chunk_spawn_times.clear();
        self.mesh_cache_version = self.mesh_cache_version.wrapping_add(1);
        self.gpu.clear_chunk_buffers();
        crate::log_info!(
            "RENDER",
            "Cleared chunk mesh cache (freed {} meshes) and reset dirty queues",
            count
        );
    }

    /// O(1) swap of active and portal dimension mesh caches on seamless portal crossing.
    pub fn swap_dimension_caches(&mut self) {
        std::mem::swap(&mut self.mesh_cache, &mut self.portal_mesh_cache);
        std::mem::swap(&mut self.gpu_mesh_tris, &mut self.portal_gpu_mesh_tris);
        std::mem::swap(&mut self.chunk_spawn_times, &mut self.portal_chunk_spawn_times);
        std::mem::swap(&mut self.pending_mesh_keys, &mut self.portal_pending_mesh_keys);
        std::mem::swap(
            &mut self.synced_unload_version,
            &mut self.portal_synced_unload_version,
        );
        std::mem::swap(
            &mut self.last_world_chunk_count,
            &mut self.last_portal_chunk_count,
        );
        std::mem::swap(&mut self.unloaded_gpu_keys, &mut self.portal_unloaded_gpu_keys);
        self.total_gpu_mesh_tris = self.gpu_mesh_tris.values().map(|&n| n as usize).sum();
        self.gpu.swap_dimension_buffers();
    }

    pub fn selected_block(&self) -> u8 {
        self.selected_block
    }

    pub fn set_selected_block(&mut self, id: u8) {
        self.selected_block = id;
    }

    pub fn clear(&mut self, camera_pitch: f32) {
        self.clear_sky(camera_pitch, [0.35, 0.55, 0.95], [0.75, 0.85, 1.0]);
    }

    pub fn clear_sky(&mut self, camera_pitch: f32, top: [f32; 3], bottom: [f32; 3]) {
        let width = self.width;
        let height = self.height;
        let max_h = height.max(1) as f32;

        threading::parallel_for_chunks_mut(
            &mut self.color_buffer,
            width * TILE_HEIGHT,
            |tile_idx, rows| {
                let y_start = tile_idx * TILE_HEIGHT;
                for (row_i, row) in rows.chunks_mut(width).enumerate() {
                    let y = y_start + row_i;
                    let t = y as f32 / max_h;
                    let t = (t + camera_pitch * 0.05).clamp(0.0, 1.0);
                    let r = top[0] + (bottom[0] - top[0]) * t;
                    let g = top[1] + (bottom[1] - top[1]) * t;
                    let b = top[2] + (bottom[2] - top[2]) * t;
                    let color = pack_color(r, g, b);
                    row.fill(color);
                }
            },
        );

        threading::parallel_for_chunks_mut(
            &mut self.depth_buffer,
            width * TILE_HEIGHT,
            |_tile_idx, chunk| {
                chunk.fill(f32::INFINITY);
            },
        );
    }

    pub fn clear_depth_buffer(&mut self) {
        self.depth_buffer.fill(f32::INFINITY);
    }

    #[inline]
    pub fn is_behind_portal(&self, camera_pos: Vec3, target_pos: Vec3) -> bool {
        super::portal::is_segment_blocked_by_portal_views(
            camera_pos,
            target_pos,
            &self.last_portal_views,
        )
    }
}

impl RenderBackend for Renderer {
    fn backend_name(&self) -> &'static str {
        self.backend_name()
    }

    fn pixel_buffer(&self) -> &[u32] {
        self.pixel_buffer()
    }

    fn depth_buffer(&self) -> &[f32] {
        &self.depth_buffer
    }

    fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn clear(&mut self, camera_pitch: f32) {
        self.clear(camera_pitch);
    }

    fn render_frame(&mut self, world: &mut World, camera: &Camera) {
        self.render_frame(world, camera);
    }
}
