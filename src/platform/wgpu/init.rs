//! WGPU adapter probing, device initialization, and texture array limit verification.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::features::rendering::atlas::TextureAtlas;

use super::types::{GpuVertex, VulkanContext, TEXTURE_LAYER_COUNT};

impl VulkanContext {
    /// Creates a WGPU offscreen renderer using `WGPU_BACKEND` or primary + GL auto-selection.
    pub fn new(width: usize, height: usize, atlas: &TextureAtlas) -> Result<Self, String> {
        Self::new_with_backends(width, height, atlas, None)
    }

    /// Creates a WGPU offscreen renderer restricted to `preferred_backends` when provided.
    pub fn new_with_backends(
        width: usize,
        height: usize,
        atlas: &TextureAtlas,
        preferred_backends: Option<::wgpu::Backends>,
    ) -> Result<Self, String> {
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

        let create_instance = |b: ::wgpu::Backends| {
            ::wgpu::Instance::new(::wgpu::InstanceDescriptor {
                backends: b,
                dx12_shader_compiler: Default::default(),
                gles_minor_version: ::wgpu::Gles3MinorVersion::Automatic,
                flags: ::wgpu::InstanceFlags::default(),
            })
        };

        let request_hw_adapter = |backends: ::wgpu::Backends| -> Option<::wgpu::Adapter> {
            let instance = create_instance(backends);
            pollster::block_on(instance.request_adapter(&::wgpu::RequestAdapterOptions {
                power_preference: ::wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            }))
        };

        let mut candidate_backends: Vec<::wgpu::Backends> = Vec::with_capacity(3);
        if preferred_backends.is_some() || std::env::var("WGPU_BACKEND").is_ok() {
            candidate_backends.push(requested_backends);
            if requested_backends != ::wgpu::Backends::all() {
                candidate_backends.push(::wgpu::Backends::all());
            }
        } else {
            // Try primary hardware API (Vulkan on Linux/Android, DX12/Vulkan on Windows, Metal on macOS)
            // first, then explicitly fall back to OpenGL/GLES if Vulkan fails limits or device init.
            candidate_backends.push(::wgpu::Backends::PRIMARY);
            candidate_backends.push(::wgpu::Backends::GL);
            candidate_backends.push(::wgpu::Backends::all());
        }

        let mut last_error = "no compatible GPU adapter found supporting rendering".to_owned();
        let mut initialized: Option<(
            ::wgpu::AdapterInfo,
            ::wgpu::Device,
            ::wgpu::Queue,
        )> = None;

        for (idx, backends) in candidate_backends.iter().copied().enumerate() {
            let mut adapter = match request_hw_adapter(backends) {
                Some(a) => a,
                None => continue,
            };

            // DLACZEGO: Older Intel iGPUs (or mobile emulators) may expose a CPU Vulkan fallback
            // (Lavapipe/SwiftShader) while supporting hardware OpenGL/GLES; prefer GL if available.
            if preferred_backends.is_none()
                && idx == 0
                && adapter.get_info().device_type == ::wgpu::DeviceType::Cpu
            {
                if let Some(gl_adapter) = request_hw_adapter(::wgpu::Backends::GL) {
                    if gl_adapter.get_info().device_type != ::wgpu::DeviceType::Cpu {
                        adapter = gl_adapter;
                    }
                }
            }

            let adapter_info = adapter.get_info();
            let adapter_limits = adapter.limits();

            if adapter_limits.max_texture_array_layers < TEXTURE_LAYER_COUNT {
                last_error = format!(
                    "GPU adapter '{}' ({:?}) supports at most {} texture array layers, but RustCraft requires at least {}.",
                    adapter_info.name,
                    adapter_info.backend,
                    adapter_limits.max_texture_array_layers,
                    TEXTURE_LAYER_COUNT
                );
                continue;
            }

            // Verify compute shader limits required by POST_PROCESS_SHADER before requesting a device
            // so GLES 3.0 / restricted mobile drivers fall back cleanly instead of panicking.
            if adapter_limits.max_storage_buffers_per_shader_stage < 2
                || adapter_limits.max_compute_invocations_per_workgroup < 256
                || adapter_limits.max_compute_workgroup_size_x < 16
                || adapter_limits.max_compute_workgroup_size_y < 16
            {
                last_error = format!(
                    "GPU adapter '{}' ({:?}) lacks required compute limits (ssbo={}, wg={}x{}, inv={}).",
                    adapter_info.name,
                    adapter_info.backend,
                    adapter_limits.max_storage_buffers_per_shader_stage,
                    adapter_limits.max_compute_workgroup_size_x,
                    adapter_limits.max_compute_workgroup_size_y,
                    adapter_limits.max_compute_invocations_per_workgroup
                );
                continue;
            }

            // DLACZEGO: Mobile GPUs (Android Vulkan / GLES) often expose smaller limits than
            // `wgpu::Limits::default()` (e.g. uniform/storage counts, buffer sizes). Request
            // downlevel-safe defaults merged with the adapter's real resolution & array layer cap.
            let mut required_limits = ::wgpu::Limits::downlevel_defaults()
                .using_resolution(adapter_limits.clone());
            required_limits.max_texture_array_layers = adapter_limits.max_texture_array_layers;
            required_limits.max_storage_buffers_per_shader_stage =
                adapter_limits.max_storage_buffers_per_shader_stage.min(8).max(2);
            required_limits.max_compute_workgroup_storage_size =
                adapter_limits.max_compute_workgroup_storage_size.min(16384);
            required_limits.max_compute_invocations_per_workgroup =
                adapter_limits.max_compute_invocations_per_workgroup.min(256);
            required_limits.max_compute_workgroup_size_x =
                adapter_limits.max_compute_workgroup_size_x.min(256);
            required_limits.max_compute_workgroup_size_y =
                adapter_limits.max_compute_workgroup_size_y.min(256);
            required_limits.max_compute_workgroup_size_z =
                adapter_limits.max_compute_workgroup_size_z.min(64);
            required_limits.max_compute_workgroups_per_dimension =
                adapter_limits.max_compute_workgroups_per_dimension.min(65535);
            required_limits.max_buffer_size = adapter_limits.max_buffer_size.min(256 * 1024 * 1024);
            required_limits.max_storage_buffer_binding_size =
                adapter_limits.max_storage_buffer_binding_size.min(128 * 1024 * 1024);

            match pollster::block_on(adapter.request_device(
                &::wgpu::DeviceDescriptor {
                    label: Some("RustCraft GPU device"),
                    required_features: ::wgpu::Features::empty(),
                    required_limits,
                },
                None,
            )) {
                Ok((device, queue)) => {
                    initialized = Some((adapter_info, device, queue));
                    break;
                }
                Err(error) => {
                    last_error = format!(
                        "failed to create GPU device on '{}' ({:?}): {error}",
                        adapter_info.name, adapter_info.backend
                    );
                }
            }
        }

        let (adapter_info, device, queue) = initialized.ok_or(last_error)?;

        let backend = adapter_info.backend;
        let gpu_name = adapter_info.name.clone();
        let driver_info = if !adapter_info.driver_info.is_empty() {
            if !adapter_info.driver.is_empty()
                && !adapter_info.driver_info.contains(&adapter_info.driver)
            {
                format!("{} {}", adapter_info.driver, adapter_info.driver_info)
            } else {
                adapter_info.driver_info.clone()
            }
        } else if !adapter_info.driver.is_empty() {
            adapter_info.driver.clone()
        } else {
            "GPU Driver".to_string()
        };
        let backend_version = match adapter_info.backend {
            ::wgpu::Backend::Vulkan => "Vulkan".to_string(),
            ::wgpu::Backend::Gl => "OpenGL / GLES".to_string(),
            ::wgpu::Backend::Dx12 => "DirectX 12".to_string(),
            ::wgpu::Backend::Metal => "Metal".to_string(),
            ::wgpu::Backend::BrowserWebGpu => "WebGPU".to_string(),
            _ => format!("{:?}", adapter_info.backend),
        };

        let texture = Self::create_texture_array(&device, &queue, atlas);
        let built = Self::build_pipelines(&device, &texture);

        let (
            target_view,
            linear_depth_view,
            depth_view,
            post_bind_group,
            color_ssbo,
            depth_ssbo,
            readback,
            depth_readback,
        ) = Self::create_targets(
            &device,
            &built.post_bind_layout,
            width as u32,
            height as u32,
        );

        let portal_entity_buffers = {
            let init_cap = size_of::<GpuVertex>().max(64);
            let make_buf = |label: &'static str| {
                let buf = device.create_buffer(&::wgpu::BufferDescriptor {
                    label: Some(label),
                    size: init_cap as u64,
                    usage: ::wgpu::BufferUsages::VERTEX | ::wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                (buf, init_cap, 0u32)
            };
            [
                make_buf("RustCraft portal 0 entity buffer"),
                make_buf("RustCraft portal 1 entity buffer"),
            ]
        };

        Ok(Self {
            device,
            queue,
            texture,
            pipeline: built.pipeline,
            cutout_pipeline: built.cutout_pipeline,
            transparent_pipeline: built.transparent_pipeline,
            sky_pipeline: built.sky_pipeline,
            portal_mask_pipeline: built.portal_mask_pipeline,
            portal_depth_clear_pipeline: built.portal_depth_clear_pipeline,
            portal_depth_restore_pipeline: built.portal_depth_restore_pipeline,
            portal_pipeline: built.portal_pipeline,
            portal_cutout_pipeline: built.portal_cutout_pipeline,
            portal_transparent_pipeline: built.portal_transparent_pipeline,
            portal_sky_pipeline: built.portal_sky_pipeline,
            bind_group: built.bind_group,
            globals_buffer: built.globals_buffer,
            portal_globals_buffers: built.portal_globals_buffers,
            portal_bind_groups: built.portal_bind_groups,
            portal_quad_buffers: built.portal_quad_buffers,
            instance_buffer: built.instance_buffer,
            instance_capacity: 8192,
            chunk_buffers: HashMap::new(),
            portal_chunk_buffers: HashMap::new(),
            portal_entity_buffers,
            target_view,
            linear_depth_view,
            depth_view,
            post_pipeline: built.post_pipeline,
            post_bind_layout: built.post_bind_layout,
            post_bind_group,
            color_ssbo,
            depth_ssbo,
            readback,
            depth_readback,
            readback_ready: [
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicBool::new(false)),
            ],
            depth_readback_ready: [
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicBool::new(false)),
            ],
            frame_index: 0,
            width: width as u32,
            height: height as u32,
            gpu_name,
            driver_info,
            backend_version,
            backend,
        })
    }
}
