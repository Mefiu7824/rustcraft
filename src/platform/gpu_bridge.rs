//! Unconditional hardware GPU bridge for `features::rendering` without platform `#[cfg]`.
//! Wraps optional `platform::wgpu::VulkanContext` on WGPU-enabled targets and no-ops elsewhere.

use std::collections::HashMap;

use crate::core::math::{Mat4, Vec3};
use crate::features::meshing::Triangle;
use crate::features::rendering::atlas::TextureAtlas;
use crate::features::world::PortalRenderView;

/// Uploaded chunk triangle counts reported back after a WGPU frame consumes staged CPU meshes.
pub struct GpuRenderResult {
    pub uploaded_main: Vec<((i32, i32), u32)>,
    pub uploaded_portal: Vec<((i32, i32), u32)>,
}

/// Target-agnostic handle to an optional WGPU hardware world renderer.
pub struct GpuBridge {
    #[cfg(all(
        not(target_arch = "wasm32"),
        not(target_arch = "powerpc"),
        not(target_os = "vita"),
        not(target_os = "xbox360"),
        not(target_os = "xenon"),
        not(feature = "xbox360")
    ))]
    inner: Option<super::wgpu::VulkanContext>,
}

impl GpuBridge {
    /// Creates an inactive bridge that falls back to software/native rendering.
    pub const fn none() -> Self {
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_arch = "powerpc"),
            not(target_os = "vita"),
            not(target_os = "xbox360"),
            not(target_os = "xenon"),
            not(feature = "xbox360")
        ))]
        {
            Self { inner: None }
        }
        #[cfg(any(
            target_arch = "wasm32",
            target_arch = "powerpc",
            target_os = "vita",
            target_os = "xbox360",
            target_os = "xenon",
            feature = "xbox360"
        ))]
        {
            Self {}
        }
    }

    /// Initializes the primary/Vulkan WGPU backend (with automatic GLES fallback) on desktop and Android hosts.
    pub fn new_vulkan(width: usize, height: usize, atlas: &TextureAtlas) -> Result<Self, String> {
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_arch = "powerpc"),
            not(target_os = "vita"),
            not(target_os = "xbox360"),
            not(target_os = "xenon"),
            not(feature = "xbox360")
        ))]
        {
            Ok(Self {
                inner: Some(super::wgpu::VulkanContext::new(width, height, atlas)?),
            })
        }
        #[cfg(any(
            target_arch = "wasm32",
            target_arch = "powerpc",
            target_os = "vita",
            target_os = "xbox360",
            target_os = "xenon",
            feature = "xbox360"
        ))]
        {
            let _ = (width, height, atlas);
            Err("Vulkan WGPU backend is not supported on this target".to_owned())
        }
    }

    /// Initializes the OpenGL/GLES WGPU backend on desktop and Android hosts.
    pub fn new_opengl(width: usize, height: usize, atlas: &TextureAtlas) -> Result<Self, String> {
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_arch = "powerpc"),
            not(target_os = "vita"),
            not(target_os = "xbox360"),
            not(target_os = "xenon"),
            not(feature = "xbox360")
        ))]
        {
            Ok(Self {
                inner: Some(super::wgpu::VulkanContext::new_with_backends(
                    width,
                    height,
                    atlas,
                    Some(::wgpu::Backends::GL),
                )?),
            })
        }
        #[cfg(any(
            target_arch = "wasm32",
            target_arch = "powerpc",
            target_os = "vita",
            target_os = "xbox360",
            target_os = "xenon",
            feature = "xbox360"
        ))]
        {
            let _ = (width, height, atlas);
            Err("OpenGL WGPU backend is not supported on this target".to_owned())
        }
    }

    #[inline(always)]
    pub fn is_active(&self) -> bool {
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_arch = "powerpc"),
            not(target_os = "vita"),
            not(target_os = "xbox360"),
            not(target_os = "xenon"),
            not(feature = "xbox360")
        ))]
        {
            self.inner.is_some()
        }
        #[cfg(any(
            target_arch = "wasm32",
            target_arch = "powerpc",
            target_os = "vita",
            target_os = "xbox360",
            target_os = "xenon",
            feature = "xbox360"
        ))]
        {
            false
        }
    }

    #[inline(always)]
    pub fn backend_name(&self) -> Option<&'static str> {
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_arch = "powerpc"),
            not(target_os = "vita"),
            not(target_os = "xbox360"),
            not(target_os = "xenon"),
            not(feature = "xbox360")
        ))]
        {
            self.inner.as_ref().map(|vk| vk.backend_name())
        }
        #[cfg(any(
            target_arch = "wasm32",
            target_arch = "powerpc",
            target_os = "vita",
            target_os = "xbox360",
            target_os = "xenon",
            feature = "xbox360"
        ))]
        {
            None
        }
    }

    #[inline(always)]
    pub fn gpu_info(&self) -> Option<(&str, &str, &str)> {
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_arch = "powerpc"),
            not(target_os = "vita"),
            not(target_os = "xbox360"),
            not(target_os = "xenon"),
            not(feature = "xbox360")
        ))]
        {
            self.inner.as_ref().map(|vk| vk.gpu_info())
        }
        #[cfg(any(
            target_arch = "wasm32",
            target_arch = "powerpc",
            target_os = "vita",
            target_os = "xbox360",
            target_os = "xenon",
            feature = "xbox360"
        ))]
        {
            None
        }
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_arch = "powerpc"),
            not(target_os = "vita"),
            not(target_os = "xbox360"),
            not(target_os = "xenon"),
            not(feature = "xbox360")
        ))]
        if let Some(vk) = self.inner.as_mut() {
            vk.resize(width, height);
        }
        #[cfg(any(
            target_arch = "wasm32",
            target_arch = "powerpc",
            target_os = "vita",
            target_os = "xbox360",
            target_os = "xenon",
            feature = "xbox360"
        ))]
        let _ = (width, height);
    }

    pub fn update_textures(&mut self, atlas: &TextureAtlas) {
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_arch = "powerpc"),
            not(target_os = "vita"),
            not(target_os = "xbox360"),
            not(target_os = "xenon"),
            not(feature = "xbox360")
        ))]
        if let Some(vk) = self.inner.as_mut() {
            vk.update_textures(atlas);
        }
        #[cfg(any(
            target_arch = "wasm32",
            target_arch = "powerpc",
            target_os = "vita",
            target_os = "xbox360",
            target_os = "xenon",
            feature = "xbox360"
        ))]
        let _ = atlas;
    }

    pub fn clear_chunk_buffers(&mut self) {
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_arch = "powerpc"),
            not(target_os = "vita"),
            not(target_os = "xbox360"),
            not(target_os = "xenon"),
            not(feature = "xbox360")
        ))]
        if let Some(vk) = self.inner.as_mut() {
            vk.clear_chunk_buffers();
        }
    }

    pub fn swap_dimension_buffers(&mut self) {
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_arch = "powerpc"),
            not(target_os = "vita"),
            not(target_os = "xbox360"),
            not(target_os = "xenon"),
            not(feature = "xbox360")
        ))]
        if let Some(vk) = self.inner.as_mut() {
            vk.swap_dimension_buffers();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_world(
        &mut self,
        mesh_cache: &mut HashMap<(i32, i32), Vec<Triangle>>,
        unloaded_keys: &[(i32, i32)],
        visible_keys: &[(i32, i32)],
        view_proj: &Mat4,
        camera: Vec3,
        pitch: f32,
        render_distance: i32,
        fog_enabled: bool,
        chunk_anim: bool,
        total_time: f32,
        chunk_spawn_times: &HashMap<(i32, i32), f32>,
        daylight: f32,
        brightness: f32,
        day_fraction: f32,
        sun_dir: Vec3,
        sky_colors: ([f32; 3], [f32; 3], [f32; 3]),
        is_rether: bool,
        portal_views: &[PortalRenderView],
        portal_mesh_cache: &mut HashMap<(i32, i32), Vec<Triangle>>,
        portal_unloaded_keys: &[(i32, i32)],
        portal_visible_keys: &[(i32, i32)],
        portal_chunk_spawn_times: &HashMap<(i32, i32), f32>,
        portal_entity_tris: &[Vec<Triangle>; 2],
        out_pixels: &mut [u32],
        out_depths: &mut [f32],
    ) -> Option<GpuRenderResult> {
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_arch = "powerpc"),
            not(target_os = "vita"),
            not(target_os = "xbox360"),
            not(target_os = "xenon"),
            not(feature = "xbox360")
        ))]
        if let Some(vk) = self.inner.as_mut() {
            let (uploaded_main, uploaded_portal) = vk.render_world(
                mesh_cache,
                unloaded_keys,
                visible_keys,
                view_proj,
                camera,
                pitch,
                render_distance,
                fog_enabled,
                chunk_anim,
                total_time,
                chunk_spawn_times,
                daylight,
                brightness,
                day_fraction,
                sun_dir,
                sky_colors,
                is_rether,
                portal_views,
                portal_mesh_cache,
                portal_unloaded_keys,
                portal_visible_keys,
                portal_chunk_spawn_times,
                portal_entity_tris,
                out_pixels,
                out_depths,
            );
            return Some(GpuRenderResult {
                uploaded_main,
                uploaded_portal,
            });
        }
        #[cfg(any(
            target_arch = "wasm32",
            target_arch = "powerpc",
            target_os = "vita",
            target_os = "xbox360",
            target_os = "xenon",
            feature = "xbox360"
        ))]
        let _ = (
            mesh_cache,
            unloaded_keys,
            visible_keys,
            view_proj,
            camera,
            pitch,
            render_distance,
            fog_enabled,
            chunk_anim,
            total_time,
            chunk_spawn_times,
            daylight,
            brightness,
            day_fraction,
            sun_dir,
            sky_colors,
            is_rether,
            portal_views,
            portal_mesh_cache,
            portal_unloaded_keys,
            portal_visible_keys,
            portal_chunk_spawn_times,
            portal_entity_tris,
            out_pixels,
            out_depths,
        );
        None
    }
}
