//! Direct-to-surface WGPU renderer (`wgpu::Surface`) eliminating GPU→CPU framebuffer readback.
//! Uses a single-buffer VRAM chunk arena + GPU compute frustum culling (`multi_draw_indirect`).

mod arena;
mod capture;
mod cull;
mod entities;
mod passes;
mod pipelines;
mod shaders;
mod skins;

use std::collections::{HashMap, HashSet};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::app::RustCraftApp;
use crate::features::meshing::{AsyncMesher, Triangle};
use crate::features::rendering::atlas::TextureAtlas;
use crate::features::world::DimensionId;

use arena::ChunkVertexArena;
use cull::GpuFrustumCuller;
use entities::{WgpuEntityBatch, WgpuEntityBuffers};
use pipelines::{OverlayUniforms, SurfacePipelines};
use skins::GpuSkinCache;
use super::types::{VulkanContext, TEXTURE_LAYER_COUNT};

pub(super) struct PortalRenderTarget {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) color_view: ::wgpu::TextureView,
    pub(super) depth_view: ::wgpu::TextureView,
    pub(super) jelly_bind_group: ::wgpu::BindGroup,
}

/// Desktop direct-surface WGPU renderer (zero readback, mega-buffer arena, GPU compute culling).
pub struct WgpuSurfaceRenderer {
    surface: ::wgpu::Surface<'static>,
    surface_config: ::wgpu::SurfaceConfiguration,
    surface_copy_src: bool,
    supported_present_modes: Vec<::wgpu::PresentMode>,
    pub(super) device: ::wgpu::Device,
    pub(super) queue: ::wgpu::Queue,
    atlas_texture: ::wgpu::Texture,
    hud_texture: ::wgpu::Texture,
    pub(super) depth_view: ::wgpu::TextureView,
    pub(super) portal_rt: Option<PortalRenderTarget>,
    pub(super) overlay_bind_group: ::wgpu::BindGroup,
    pipes: SurfacePipelines,
    skin_cache: GpuSkinCache,
    entity_batch: WgpuEntityBatch,
    entity_buffers: WgpuEntityBuffers,
    cullers: Vec<GpuFrustumCuller>,
    pub(super) has_mdi: bool,
    pub(super) has_mdi_count: bool,

    pub(super) surface_width: u32,
    pub(super) surface_height: u32,
    hud_width: u32,
    hud_height: u32,
    pub(super) instance_capacity: usize,

    pub(super) async_mesher: AsyncMesher,
    chunk_arena: ChunkVertexArena,
    portal_arena: ChunkVertexArena,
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
    pub(super) dirty_candidates: Vec<(u8, i64, (i32, i32))>,
    pub(super) synced_unload_version: u64,
    pub(super) portal_synced_unload_version: u64,
    pub(super) last_world_chunk_count: usize,
    pub(super) last_portal_chunk_count: usize,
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

            let adapter_features = adapter.features();
            let has_compute = limits.max_storage_buffers_per_shader_stage >= 4
                && limits.max_compute_invocations_per_workgroup >= 64
                && limits.max_compute_workgroup_size_x >= 64;
            let has_mdi = has_compute
                && adapter_features.contains(::wgpu::Features::MULTI_DRAW_INDIRECT);
            let has_mdi_count = has_mdi
                && adapter_features.contains(::wgpu::Features::MULTI_DRAW_INDIRECT_COUNT);

            let mut required_features = ::wgpu::Features::empty();
            if has_mdi {
                required_features |= ::wgpu::Features::MULTI_DRAW_INDIRECT;
            }
            if has_mdi_count {
                required_features |= ::wgpu::Features::MULTI_DRAW_INDIRECT_COUNT;
            }

            let max_buffer_size = limits.max_buffer_size.min(256 * 1024 * 1024);
            let mut required_limits =
                ::wgpu::Limits::downlevel_defaults().using_resolution(limits.clone());
            required_limits.max_texture_array_layers = limits.max_texture_array_layers;
            required_limits.max_buffer_size = max_buffer_size;
            if has_mdi {
                required_limits.max_storage_buffers_per_shader_stage =
                    limits.max_storage_buffers_per_shader_stage.min(8).max(4);
                required_limits.max_compute_workgroup_storage_size =
                    limits.max_compute_workgroup_storage_size.min(16384);
                required_limits.max_compute_invocations_per_workgroup =
                    limits.max_compute_invocations_per_workgroup.min(256).max(64);
                required_limits.max_compute_workgroup_size_x =
                    limits.max_compute_workgroup_size_x.min(256).max(64);
                required_limits.max_compute_workgroup_size_y =
                    limits.max_compute_workgroup_size_y.min(256).max(1);
                required_limits.max_compute_workgroup_size_z =
                    limits.max_compute_workgroup_size_z.min(64).max(1);
                required_limits.max_compute_workgroups_per_dimension =
                    limits.max_compute_workgroups_per_dimension.min(65535);
                required_limits.max_storage_buffer_binding_size =
                    limits.max_storage_buffer_binding_size.min(128 * 1024 * 1024);
            }

            match pollster::block_on(adapter.request_device(
                &::wgpu::DeviceDescriptor {
                    label: Some("RustCraft direct surface GPU device"),
                    required_features,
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
                    init_result = Some((
                        surface,
                        caps,
                        info,
                        device,
                        queue,
                        max_buffer_size,
                        has_mdi,
                        has_mdi_count,
                    ));
                    break;
                }
                Err(e) => {
                    last_error = format!("request_device failed for '{}': {e}", info.name);
                }
            }
        }

        let (surface, caps, info, device, queue, max_buffer_size, has_mdi, has_mdi_count) =
            init_result.ok_or(last_error)?;
        let format = pick_surface_format(&caps.formats);
        let present_mode = pick_present_mode(&caps.present_modes, fps_limit);
        let surface_copy_src = caps.usages.contains(::wgpu::TextureUsages::COPY_SRC);
        let sw = surface_width.max(1);
        let sh = surface_height.max(1);
        let mut usage = ::wgpu::TextureUsages::RENDER_ATTACHMENT;
        if surface_copy_src {
            usage |= ::wgpu::TextureUsages::COPY_SRC;
        }
        let surface_config = ::wgpu::SurfaceConfiguration {
            usage,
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
        let skin_cache = GpuSkinCache::new(&device, &queue);
        let instance_capacity = 4096usize;
        let pipes = SurfacePipelines::build(
            &device,
            &atlas_view,
            skin_cache.view(),
            format,
            instance_capacity,
        );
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
        let mut cullers = Vec::new();
        if has_mdi {
            cullers.push(GpuFrustumCuller::new(&device, has_mdi_count));
        }
        // Up to 12 slabs * 256 MB = 3 GB VRAM for massive render distances (RD 64-128),
        // with automatic farthest-chunk eviction if all slabs fill up.
        let chunk_arena = ChunkVertexArena::new(&device, max_buffer_size, 12);
        // DLACZEGO: `portal_arena` swaps roles with `chunk_arena` on seamless portal crossings, so
        // it must share the same slab limit (slab 0 starts lazily at 12 MB until actually needed).
        let portal_arena = ChunkVertexArena::new(&device, max_buffer_size, 12);

        let mode_tag = if has_mdi_count {
            "Direct + GPU Cull/MDIC"
        } else if has_mdi {
            "Direct + GPU Cull/MDI"
        } else {
            "Direct Surface"
        };
        let backend_version = match info.backend {
            ::wgpu::Backend::Vulkan => format!("Vulkan ({mode_tag})"),
            ::wgpu::Backend::Dx12 => format!("DirectX 12 ({mode_tag})"),
            ::wgpu::Backend::Metal => format!("Metal ({mode_tag})"),
            ::wgpu::Backend::Gl => format!("OpenGL/GLES ({mode_tag})"),
            _ => format!("WGPU ({mode_tag})"),
        };

        crate::log_info!(
            "GPU",
            "Direct WGPU surface initialized: {} ({:?}, {}, format={:?}, present={:?}, {}x{})",
            info.name,
            info.backend,
            mode_tag,
            format,
            present_mode,
            sw,
            sh
        );

        Ok(Self {
            surface,
            surface_config,
            surface_copy_src,
            supported_present_modes: caps.present_modes,
            device,
            queue,
            atlas_texture,
            hud_texture,
            depth_view,
            portal_rt: None,
            overlay_bind_group,
            pipes,
            skin_cache,
            entity_batch: WgpuEntityBatch::default(),
            entity_buffers,
            cullers,
            has_mdi,
            has_mdi_count,
            surface_width: sw,
            surface_height: sh,
            hud_width: hw,
            hud_height: hh,
            instance_capacity,
            async_mesher: AsyncMesher::new(),
            chunk_arena,
            portal_arena,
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
            portal_synced_unload_version: 0,
            last_world_chunk_count: 0,
            last_portal_chunk_count: 0,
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
        self.portal_rt = None;
    }

    pub(super) fn ensure_portal_rt(&mut self) {
        let sw = self.surface_width.max(1);
        let sh = self.surface_height.max(1);
        let needs_alloc = match &self.portal_rt {
            Some(rt) => rt.width != sw || rt.height != sh,
            None => true,
        };
        if !needs_alloc {
            return;
        }
        let color_tex = self.device.create_texture(&::wgpu::TextureDescriptor {
            label: Some("RustCraft surface portal color RT"),
            size: ::wgpu::Extent3d {
                width: sw,
                height: sh,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: ::wgpu::TextureDimension::D2,
            format: self.surface_config.format,
            usage: ::wgpu::TextureUsages::RENDER_ATTACHMENT | ::wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&::wgpu::TextureViewDescriptor::default());
        let depth_view = create_depth_view(&self.device, sw, sh);
        let jelly_bind_group = self.device.create_bind_group(&::wgpu::BindGroupDescriptor {
            label: Some("RustCraft surface portal jelly BG"),
            layout: &self.pipes.portal_jelly_bind_layout,
            entries: &[
                ::wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.pipes.portal_jelly_uniform_buffer.as_entire_binding(),
                },
                ::wgpu::BindGroupEntry {
                    binding: 1,
                    resource: ::wgpu::BindingResource::TextureView(&color_view),
                },
                ::wgpu::BindGroupEntry {
                    binding: 2,
                    resource: ::wgpu::BindingResource::Sampler(&self.pipes.portal_jelly_sampler),
                },
            ],
        });
        self.portal_rt = Some(PortalRenderTarget {
            width: sw,
            height: sh,
            color_view,
            depth_view,
            jelly_bind_group,
        });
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
            self.chunk_arena.clear();
            self.portal_arena.clear();
            if self.cullers.len() > 1 {
                self.cullers.truncate(1);
            }
            self.mesh_cache.clear();
            self.portal_mesh_cache.clear();
            self.gpu_mesh_tris.clear();
            self.portal_gpu_mesh_tris.clear();
            self.total_gpu_mesh_tris = 0;
            self.chunk_spawn_times.clear();
            self.portal_chunk_spawn_times.clear();
            self.pending_mesh_keys.clear();
            self.portal_pending_mesh_keys.clear();
            self.synced_unload_version = 0;
            self.portal_synced_unload_version = 0;
            self.last_world_chunk_count = 0;
            self.last_portal_chunk_count = 0;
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

        let want_f2 = app.screenshot_requested;
        let want_prof = app.needs_profiler_screenshot();
        let want_thumb = app.uses_live_3d_scene()
            && (app.thumbnail_capture_requested
                || (app.last_clean_thumbnail.is_none() && self.chunk_arena.len() > 0));
        let any_capture = want_f2 || want_prof || want_thumb;

        if !any_capture {
            if app.uses_live_3d_scene() {
                self.render_3d_scene_and_hud(app, &surface_view, None);
            } else {
                self.render_2d_only(app, &surface_view);
            }
            frame.present();
            return;
        }

        let sw = self.surface_width;
        let sh = self.surface_height;
        let fmt = self.surface_config.format;

        if self.surface_copy_src {
            if app.uses_live_3d_scene() {
                let thumb_tex = want_thumb.then_some(&frame.texture);
                self.render_3d_scene_and_hud(app, &surface_view, thumb_tex);
            } else {
                self.render_2d_only(app, &surface_view);
            }
            if want_f2 || want_prof {
                if let Some(px) =
                    capture::readback_texture_xrgb(&self.device, &self.queue, &frame.texture, sw, sh, fmt)
                {
                    if want_f2 {
                        app.screenshot_requested = false;
                        app.save_f2_screenshot_from_pixels(&px, sw as usize, sh as usize, None);
                    }
                    if want_prof {
                        app.submit_profiler_screenshot_sized(&px, sw as usize, sh as usize);
                    }
                }
            }
            frame.present();
        } else {
            // Fallback for rare swapchains without COPY_SRC: render capture frame to transient texture, then blit.
            let temp_tex = self.device.create_texture(&::wgpu::TextureDescriptor {
                label: Some("RustCraft capture fallback target"),
                size: ::wgpu::Extent3d {
                    width: sw,
                    height: sh,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: ::wgpu::TextureDimension::D2,
                format: fmt,
                usage: ::wgpu::TextureUsages::RENDER_ATTACHMENT
                    | ::wgpu::TextureUsages::COPY_SRC
                    | ::wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let temp_view = temp_tex.create_view(&::wgpu::TextureViewDescriptor::default());
            if app.uses_live_3d_scene() {
                self.render_3d_scene_and_hud(app, &temp_view, want_thumb.then_some(&temp_tex));
            } else {
                self.render_2d_only(app, &temp_view);
            }
            if want_f2 || want_prof {
                if let Some(px) =
                    capture::readback_texture_xrgb(&self.device, &self.queue, &temp_tex, sw, sh, fmt)
                {
                    if want_f2 {
                        app.screenshot_requested = false;
                        app.save_f2_screenshot_from_pixels(&px, sw as usize, sh as usize, None);
                    }
                    if want_prof {
                        app.submit_profiler_screenshot_sized(&px, sw as usize, sh as usize);
                    }
                }
            }
            let blit_bg = create_overlay_bind_group(
                &self.device,
                &self.pipes.overlay_bind_layout,
                &self.pipes.overlay_uniform_buffer,
                &temp_view,
                &self.pipes.hud_sampler,
            );
            let ov = OverlayUniforms {
                params0: [0.0; 4],
                params1: [0.0; 4],
                biome_color: [1.0; 4],
                hud_flags: [1, 0, 0, 0],
            };
            self.queue.write_buffer(
                &self.pipes.overlay_uniform_buffer,
                (4 * pipelines::UNIFORM_STRIDE) as u64,
                bytemuck::bytes_of(&ov),
            );
            let mut enc = self
                .device
                .create_command_encoder(&::wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = enc.begin_render_pass(&::wgpu::RenderPassDescriptor {
                    label: Some("RustCraft capture fallback blit"),
                    color_attachments: &[Some(::wgpu::RenderPassColorAttachment {
                        view: &surface_view,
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
                pass.set_bind_group(0, &blit_bg, &[(4 * pipelines::UNIFORM_STRIDE) as u32]);
                pass.draw(0..3, 0..1);
            }
            self.queue.submit(Some(enc.finish()));
            frame.present();
        }
    }
}

#[cfg(test)]
mod tests;
