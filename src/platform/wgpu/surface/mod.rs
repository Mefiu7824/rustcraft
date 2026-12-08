//! Direct-to-surface WGPU renderer (`wgpu::Surface`) eliminating GPU→CPU framebuffer readback.
//! Renders terrain, portals, entities, post-FX, and HUD directly onto the desktop swapchain.

mod entities;
mod passes;
mod pipelines;
mod shaders;

use std::collections::{HashMap, HashSet};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::app::RustCraftApp;
use crate::features::meshing::{AsyncMesher, Triangle};
use crate::features::rendering::atlas::TextureAtlas;
use crate::features::world::DimensionId;

use entities::{WgpuEntityBatch, WgpuEntityBuffers};
use pipelines::{OverlayUniforms, SurfacePipelines};
use super::types::{GpuChunk, VulkanContext, TEXTURE_LAYER_COUNT};

/// Desktop direct-surface WGPU renderer (zero readback, native window resolution 3D + HUD overlay).
pub struct WgpuSurfaceRenderer {
    surface: ::wgpu::Surface<'static>,
    surface_config: ::wgpu::SurfaceConfiguration,
    supported_present_modes: Vec<::wgpu::PresentMode>,
    pub(super) device: ::wgpu::Device,
    pub(super) queue: ::wgpu::Queue,
    atlas_texture: ::wgpu::Texture,
    hud_texture: ::wgpu::Texture,
    pub(super) depth_view: ::wgpu::TextureView,
    pub(super) overlay_bind_group: ::wgpu::BindGroup,
    pipes: SurfacePipelines,
    entity_batch: WgpuEntityBatch,
    entity_buffers: WgpuEntityBuffers,

    pub(super) surface_width: u32,
    pub(super) surface_height: u32,
    hud_width: u32,
    hud_height: u32,
    pub(super) instance_capacity: usize,

    pub(super) async_mesher: AsyncMesher,
    pub(super) chunk_buffers: HashMap<(i32, i32), GpuChunk>,
    pub(super) portal_chunk_buffers: HashMap<(i32, i32), GpuChunk>,
    pub(super) mesh_cache: HashMap<(i32, i32), Vec<Triangle>>,
    pub(super) portal_mesh_cache: HashMap<(i32, i32), Vec<Triangle>>,
    pub(super) gpu_mesh_tris: HashMap<(i32, i32), u32>,
    pub(super) portal_gpu_mesh_tris: HashMap<(i32, i32), u32>,
    pub(super) total_gpu_mesh_tris: usize,
    pub(super) chunk_spawn_times: HashMap<(i32, i32), f32>,
    pub(super) portal_chunk_spawn_times: HashMap<(i32, i32), f32>,
    pub(super) pending_mesh_keys: HashSet<(i32, i32)>,
    pub(super) portal_pending_mesh_keys: HashSet<(i32, i32)>,
    pub(super) visible_keys: Vec<(i32, i32)>,
    pub(super) portal_visible_keys: Vec<(i32, i32)>,
    pub(super) unloaded_keys: Vec<(i32, i32)>,
    pub(super) dirty_candidates: Vec<(bool, i64, (i32, i32))>,
    pub(super) synced_unload_version: u64,
    pub(super) last_world_chunk_count: usize,
    pub(super) last_world_dim: DimensionId,
    synced_textures_ver: u64,
    synced_mesh_ver: u64,

    backend: ::wgpu::Backend,
    gpu_name: String,
    driver_info: String,
    backend_version: String,
}

fn create_depth_view(device: &::wgpu::Device, width: u32, height: u32) -> ::wgpu::TextureView {
    let tex = device.create_texture(&::wgpu::TextureDescriptor {
        label: Some("RustCraft surface depth-stencil"),
        size: ::wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: ::wgpu::TextureDimension::D2,
        format: ::wgpu::TextureFormat::Depth24PlusStencil8,
        usage: ::wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    tex.create_view(&::wgpu::TextureViewDescriptor::default())
}

fn create_hud_texture(
    device: &::wgpu::Device,
    width: u32,
    height: u32,
) -> (::wgpu::Texture, ::wgpu::TextureView) {
    // DLACZEGO: CPU `pixel_buffer()` stores 0xAARRGGBB u32s, which on little-endian matches
    // `Bgra8Unorm` byte-for-byte, enabling zero-conversion `queue.write_texture` uploads.
    let tex = device.create_texture(&::wgpu::TextureDescriptor {
        label: Some("RustCraft surface HUD texture"),
        size: ::wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: ::wgpu::TextureDimension::D2,
        format: ::wgpu::TextureFormat::Bgra8Unorm,
        usage: ::wgpu::TextureUsages::TEXTURE_BINDING | ::wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&::wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn create_overlay_bind_group(
    device: &::wgpu::Device,
    layout: &::wgpu::BindGroupLayout,
    uniform_buffer: &::wgpu::Buffer,
    hud_view: &::wgpu::TextureView,
    hud_sampler: &::wgpu::Sampler,
) -> ::wgpu::BindGroup {
    device.create_bind_group(&::wgpu::BindGroupDescriptor {
        label: Some("RustCraft surface overlay BG"),
        layout,
        entries: &[
            ::wgpu::BindGroupEntry {
                binding: 0,
                resource: ::wgpu::BindingResource::Buffer(::wgpu::BufferBinding {
                    buffer: uniform_buffer,
                    offset: 0,
                    size: ::wgpu::BufferSize::new(size_of::<OverlayUniforms>() as u64),
                }),
            },
            ::wgpu::BindGroupEntry {
                binding: 1,
                resource: ::wgpu::BindingResource::TextureView(hud_view),
            },
            ::wgpu::BindGroupEntry {
                binding: 2,
                resource: ::wgpu::BindingResource::Sampler(hud_sampler),
            },
        ],
    })
}

fn pick_present_mode(modes: &[::wgpu::PresentMode], fps_limit: u32) -> ::wgpu::PresentMode {
    if fps_limit == 0 || fps_limit > 60 {
        if modes.contains(&::wgpu::PresentMode::Immediate) {
            return ::wgpu::PresentMode::Immediate;
        }
        if modes.contains(&::wgpu::PresentMode::Mailbox) {
            return ::wgpu::PresentMode::Mailbox;
        }
    }
    ::wgpu::PresentMode::Fifo
}

fn pick_surface_format(formats: &[::wgpu::TextureFormat]) -> ::wgpu::TextureFormat {
    // DLACZEGO: Shaders output sRGB-encoded colors directly (matching software/minifb); prefer
    // non-sRGB swapchain formats so the GPU does not apply a second gamma curve.
    for &f in formats {
        if !f.is_srgb() {
            return f;
        }
    }
    formats
        .first()
        .copied()
        .unwrap_or(::wgpu::TextureFormat::Bgra8Unorm)
}

impl WgpuSurfaceRenderer {
    /// Creates a direct-surface WGPU renderer attached to `window`.
    ///
    /// # Safety
    /// The caller must ensure `WgpuSurfaceRenderer` is dropped before `window` is closed/dropped.
    pub unsafe fn new<W>(
        window: &W,
        surface_width: u32,
        surface_height: u32,
        hud_width: u32,
        hud_height: u32,
        atlas: &TextureAtlas,
        preferred_backends: Option<::wgpu::Backends>,
        fps_limit: u32,
    ) -> Result<Self, String>
    where
        W: HasWindowHandle + HasDisplayHandle,
    {
        let requested_backends = if let Some(b) = preferred_backends {
            b
        } else if let Ok(val) = std::env::var("WGPU_BACKEND") {
            match val.to_lowercase().as_str() {
                "gl" | "opengl" | "gles" => ::wgpu::Backends::GL,
                "vulkan" | "vk" => ::wgpu::Backends::VULKAN,
                "dx12" => ::wgpu::Backends::DX12,
                "metal" => ::wgpu::Backends::METAL,
                "primary" => ::wgpu::Backends::PRIMARY,
                "all" => ::wgpu::Backends::all(),
                _ => ::wgpu::Backends::PRIMARY | ::wgpu::Backends::GL,
            }
        } else {
            ::wgpu::Backends::PRIMARY | ::wgpu::Backends::GL
        };

        let mut candidate_backends = Vec::with_capacity(3);
        if preferred_backends.is_some() || std::env::var("WGPU_BACKEND").is_ok() {
            candidate_backends.push(requested_backends);
            if requested_backends != ::wgpu::Backends::all() {
                candidate_backends.push(::wgpu::Backends::all());
            }
        } else {
            candidate_backends.push(::wgpu::Backends::PRIMARY);
            candidate_backends.push(::wgpu::Backends::GL);
        }

        let mut last_error = "No compatible WGPU surface adapter found".to_owned();
        let mut init_result = None;

        for backends in candidate_backends {
            let instance = ::wgpu::Instance::new(::wgpu::InstanceDescriptor {
                backends,
                dx12_shader_compiler: Default::default(),
                gles_minor_version: ::wgpu::Gles3MinorVersion::Automatic,
                flags: ::wgpu::InstanceFlags::default(),
            });
            // SAFETY: Caller guarantees `window` outlives `WgpuSurfaceRenderer`.
            let target = match unsafe { ::wgpu::SurfaceTargetUnsafe::from_window(window) } {
                Ok(t) => t,
                Err(e) => {
                    last_error = format!("Failed to extract raw window handle: {e}");
                    continue;
                }
            };
            // SAFETY: Caller guarantees `window` outlives `WgpuSurfaceRenderer`.
            let surface = match unsafe { instance.create_surface_unsafe(target) } {
                Ok(s) => s,
                Err(e) => {
                    last_error = format!("Failed to create WGPU surface ({backends:?}): {e}");
                    continue;
                }
            };
            let adapter = match pollster::block_on(instance.request_adapter(
                &::wgpu::RequestAdapterOptions {
                    power_preference: ::wgpu::PowerPreference::HighPerformance,
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: false,
                },
            )) {
                Some(a) => a,
                None => {
                    last_error = format!("No WGPU adapter compatible with surface ({backends:?})");
                    continue;
                }
            };

            let info = adapter.get_info();
            let limits = adapter.limits();
            if limits.max_texture_array_layers < TEXTURE_LAYER_COUNT {
                last_error = format!(
                    "Adapter '{}' supports {} texture layers, need {}",
                    info.name, limits.max_texture_array_layers, TEXTURE_LAYER_COUNT
                );
                continue;
            }

            let mut required_limits =
                ::wgpu::Limits::downlevel_defaults().using_resolution(limits.clone());
            required_limits.max_texture_array_layers = limits.max_texture_array_layers;
            required_limits.max_buffer_size = limits.max_buffer_size.min(256 * 1024 * 1024);

            match pollster::block_on(adapter.request_device(
                &::wgpu::DeviceDescriptor {
                    label: Some("RustCraft direct surface GPU device"),
                    required_features: ::wgpu::Features::empty(),
                    required_limits,
                },
                None,
            )) {
                Ok((device, queue)) => {
                    let caps = surface.get_capabilities(&adapter);
                    if caps.formats.is_empty() {
                        last_error = "WGPU surface reported zero supported formats".to_owned();
                        continue;
                    }
                    init_result = Some((surface, caps, info, device, queue));
                    break;
                }
                Err(e) => {
                    last_error = format!("request_device failed for '{}': {e}", info.name);
                }
            }
        }

        let (surface, caps, info, device, queue) = init_result.ok_or(last_error)?;
        let format = pick_surface_format(&caps.formats);
        let present_mode = pick_present_mode(&caps.present_modes, fps_limit);
        let sw = surface_width.max(1);
        let sh = surface_height.max(1);
        let surface_config = ::wgpu::SurfaceConfiguration {
            usage: ::wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: sw,
            height: sh,
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(::wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
        };
        surface.configure(&device, &surface_config);

        let atlas_texture = VulkanContext::create_texture_array(&device, &queue, atlas);
        let atlas_view = atlas_texture.create_view(&::wgpu::TextureViewDescriptor {
            dimension: Some(::wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let instance_capacity = 4096usize;
        let pipes = SurfacePipelines::build(&device, &atlas_view, format, instance_capacity);
        let depth_view = create_depth_view(&device, sw, sh);
        let hw = hud_width.max(1);
        let hh = hud_height.max(1);
        let (hud_texture, hud_view) = create_hud_texture(&device, hw, hh);
        let overlay_bind_group = create_overlay_bind_group(
            &device,
            &pipes.overlay_bind_layout,
            &pipes.overlay_uniform_buffer,
            &hud_view,
            &pipes.hud_sampler,
        );
        let entity_buffers = WgpuEntityBuffers::new(&device);

        let backend_version = match info.backend {
            ::wgpu::Backend::Vulkan => "Vulkan (Direct Surface)",
            ::wgpu::Backend::Dx12 => "DirectX 12 (Direct Surface)",
            ::wgpu::Backend::Metal => "Metal (Direct Surface)",
            ::wgpu::Backend::Gl => "OpenGL/GLES (Direct Surface)",
            _ => "WGPU (Direct Surface)",
        }
        .to_owned();

        crate::log_info!(
            "GPU",
            "Direct WGPU surface initialized: {} ({:?}, format={:?}, present={:?}, {}x{})",
            info.name,
            info.backend,
            format,
            present_mode,
            sw,
            sh
        );

        Ok(Self {
            surface,
            surface_config,
            supported_present_modes: caps.present_modes,
            device,
            queue,
            atlas_texture,
            hud_texture,
            depth_view,
            overlay_bind_group,
            pipes,
            entity_batch: WgpuEntityBatch::default(),
            entity_buffers,
            surface_width: sw,
            surface_height: sh,
            hud_width: hw,
            hud_height: hh,
            instance_capacity,
            async_mesher: AsyncMesher::new(),
            chunk_buffers: HashMap::new(),
            portal_chunk_buffers: HashMap::new(),
            mesh_cache: HashMap::new(),
            portal_mesh_cache: HashMap::new(),
            gpu_mesh_tris: HashMap::new(),
            portal_gpu_mesh_tris: HashMap::new(),
            total_gpu_mesh_tris: 0,
            chunk_spawn_times: HashMap::new(),
            portal_chunk_spawn_times: HashMap::new(),
            pending_mesh_keys: HashSet::new(),
            portal_pending_mesh_keys: HashSet::new(),
            visible_keys: Vec::new(),
            portal_visible_keys: Vec::new(),
            unloaded_keys: Vec::new(),
            dirty_candidates: Vec::new(),
            synced_unload_version: 0,
            last_world_chunk_count: 0,
            last_world_dim: DimensionId::Overworld,
            synced_textures_ver: 0,
            synced_mesh_ver: 0,
            backend: info.backend,
            gpu_name: info.name,
            driver_info: if info.driver_info.is_empty() {
                info.driver
            } else {
                info.driver_info
            },
            backend_version,
        })
    }

    pub fn backend_id(&self) -> &'static str {
        match self.backend {
            ::wgpu::Backend::Vulkan => "vulkan",
            ::wgpu::Backend::Gl => "opengl",
            ::wgpu::Backend::Dx12 => "dx12",
            ::wgpu::Backend::Metal => "metal",
            _ => "gpu",
        }
    }

    pub fn gpu_info(&self) -> (&str, &str, &str) {
        (&self.gpu_name, &self.driver_info, &self.backend_version)
    }

    pub fn resize(&mut self, surface_width: u32, surface_height: u32) {
        let sw = surface_width.max(1);
        let sh = surface_height.max(1);
        if sw == self.surface_width && sh == self.surface_height {
            return;
        }
        self.surface_width = sw;
        self.surface_height = sh;
        self.surface_config.width = sw;
        self.surface_config.height = sh;
        self.surface.configure(&self.device, &self.surface_config);
        self.depth_view = create_depth_view(&self.device, sw, sh);
    }

    pub fn set_fps_limit(&mut self, fps_limit: u32) {
        let mode = pick_present_mode(&self.supported_present_modes, fps_limit);
        if mode != self.surface_config.present_mode {
            self.surface_config.present_mode = mode;
            self.surface.configure(&self.device, &self.surface_config);
        }
    }

    pub(super) fn upload_hud_buffer(&mut self, pixels: &[u32], width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if w != self.hud_width || h != self.hud_height {
            self.hud_width = w;
            self.hud_height = h;
            let (tex, view) = create_hud_texture(&self.device, w, h);
            self.hud_texture = tex;
            self.overlay_bind_group = create_overlay_bind_group(
                &self.device,
                &self.pipes.overlay_bind_layout,
                &self.pipes.overlay_uniform_buffer,
                &view,
                &self.pipes.hud_sampler,
            );
        }
        let expected = (w as usize) * (h as usize);
        if pixels.len() < expected {
            return;
        }
        self.queue.write_texture(
            ::wgpu::ImageCopyTexture {
                texture: &self.hud_texture,
                mip_level: 0,
                origin: ::wgpu::Origin3d::ZERO,
                aspect: ::wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&pixels[..expected]),
            ::wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            ::wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    }

    pub fn render_frame(&mut self, app: &mut RustCraftApp) {
        if app.renderer.textures_version != self.synced_textures_ver {
            for layer in 0..TEXTURE_LAYER_COUNT {
                let texels = &app
                    .renderer
                    .textures
                    .get(VulkanContext::texture_id_from_layer(layer))
                    .texels;
                VulkanContext::upload_layer_mipmaps(&self.queue, &self.atlas_texture, layer, texels);
            }
            self.synced_textures_ver = app.renderer.textures_version;
        }
        if app.renderer.mesh_cache_version != self.synced_mesh_ver {
            self.chunk_buffers.clear();
            self.portal_chunk_buffers.clear();
            self.mesh_cache.clear();
            self.portal_mesh_cache.clear();
            self.gpu_mesh_tris.clear();
            self.portal_gpu_mesh_tris.clear();
            self.total_gpu_mesh_tris = 0;
            self.chunk_spawn_times.clear();
            self.portal_chunk_spawn_times.clear();
            self.pending_mesh_keys.clear();
            self.portal_pending_mesh_keys.clear();
            self.async_mesher.invalidate_pending();
            self.synced_mesh_ver = app.renderer.mesh_cache_version;
        }

        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(::wgpu::SurfaceError::Lost | ::wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.surface_config);
                return;
            }
            Err(::wgpu::SurfaceError::Timeout) => return,
            Err(::wgpu::SurfaceError::OutOfMemory) => {
                crate::log_error!("GPU", "WGPU surface out of memory!");
                return;
            }
        };
        let surface_view = frame
            .texture
            .create_view(&::wgpu::TextureViewDescriptor::default());

        if app.uses_live_3d_scene() {
            self.render_3d_scene_and_hud(app, &surface_view);
        } else {
            self.render_2d_only(app, &surface_view);
        }

        frame.present();
    }
}

#[cfg(test)]
mod tests {
    use super::entities::{WgpuEntityBatch, WgpuEntityVertex, NO_TEXTURE_LAYER};
    use super::pipelines::{OverlayUniforms, UNIFORM_STRIDE};
    use crate::core::math::Vec3;
    use crate::features::rendering::gpu_batch::EntityQuadSink;
    use crate::graphics::atlas::TextureId;

    #[test]
    fn surface_vertex_and_uniform_layouts_match_wgsl() {
        assert_eq!(size_of::<WgpuEntityVertex>(), 32);
        assert_eq!(size_of::<OverlayUniforms>(), 64);
        assert!(size_of::<OverlayUniforms>() <= UNIFORM_STRIDE);
    }

    #[test]
    fn entity_batch_emits_indexed_quads() {
        let mut batch = WgpuEntityBatch::default();
        batch.push_textured_quad(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            TextureId::Stone,
            [1.0, 1.0, 1.0, 1.0],
            [0, 0, 0, 0],
        );
        batch.push_untextured_quad(
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(0.0, 1.0, 1.0),
            [0.5, 0.5, 0.5, 0.5],
        );
        assert_eq!(batch.verts.len(), 8);
        assert_eq!(batch.indices, vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
        assert_eq!(batch.verts[0].texture_layer, TextureId::Stone.layer());
        assert_eq!(batch.verts[4].texture_layer, NO_TEXTURE_LAYER);
    }

    #[test]
    fn surface_pipelines_build_and_validate() {
        let instance = ::wgpu::Instance::default();
        let Some(adapter) = pollster::block_on(instance.request_adapter(
            &::wgpu::RequestAdapterOptions {
                power_preference: ::wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            },
        )) else {
            return;
        };
        let limits = adapter.limits();
        let mut required_limits =
            ::wgpu::Limits::downlevel_defaults().using_resolution(limits.clone());
        required_limits.max_texture_array_layers = limits.max_texture_array_layers;
        let Ok((device, _queue)) = pollster::block_on(adapter.request_device(
            &::wgpu::DeviceDescriptor {
                label: Some("Surface pipeline test device"),
                required_features: ::wgpu::Features::empty(),
                required_limits,
            },
            None,
        )) else {
            return;
        };
        let dummy_atlas = device.create_texture(&::wgpu::TextureDescriptor {
            label: Some("test atlas"),
            size: ::wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 2,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: ::wgpu::TextureDimension::D2,
            format: ::wgpu::TextureFormat::Rgba8Unorm,
            usage: ::wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let atlas_view = dummy_atlas.create_view(&::wgpu::TextureViewDescriptor {
            dimension: Some(::wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let _pipes = super::pipelines::SurfacePipelines::build(
            &device,
            &atlas_view,
            ::wgpu::TextureFormat::Bgra8Unorm,
            64,
        );
    }
}
