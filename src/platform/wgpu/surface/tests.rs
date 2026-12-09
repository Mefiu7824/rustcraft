//! Unit & real-GPU validation tests for `WgpuSurfaceRenderer`, `SpanAllocator`, and `GpuFrustumCuller`.

use std::collections::HashMap;

use crate::core::math::{Mat4, Vec3};
use crate::features::rendering::gpu_batch::EntityQuadSink;
use crate::graphics::atlas::TextureId;
use crate::graphics::camera::Camera;

use super::arena::{ArenaChunkEntry, SpanAllocator, VertexSpan};
use super::cull::{ChunkGpuMeta, CullUniforms, DrawIndirectCmd, GpuFrustumCuller};
use super::entities::{WgpuEntityBatch, WgpuEntityVertex, NO_TEXTURE_LAYER};
use super::pipelines::{OverlayUniforms, PortalJellyUniforms, SurfacePipelines, UNIFORM_STRIDE};

#[test]
fn surface_vertex_and_uniform_layouts_match_wgsl() {
    assert_eq!(size_of::<WgpuEntityVertex>(), 32);
    assert_eq!(size_of::<OverlayUniforms>(), 64);
    assert!(size_of::<OverlayUniforms>() <= UNIFORM_STRIDE);
    assert_eq!(size_of::<PortalJellyUniforms>(), 80);
    assert_eq!(size_of::<CullUniforms>(), 128);
    assert_eq!(size_of::<ChunkGpuMeta>(), 64);
    assert_eq!(size_of::<DrawIndirectCmd>(), 16);
}

#[test]
fn span_allocator_coalesces_and_reuses_freed_ranges() {
    let mut alloc = SpanAllocator::default();
    let (s0, c0) = alloc.alloc(30); // aligned -> 32
    let (s1, c1) = alloc.alloc(60); // aligned -> 64
    let (s2, c2) = alloc.alloc(16); // aligned -> 16
    assert_eq!((s0, c0), (0, 32));
    assert_eq!((s1, c1), (32, 64));
    assert_eq!((s2, c2), (96, 16));
    assert_eq!(alloc.used_end, 112);

    // Free middle, then allocate smaller chunk inside it
    alloc.free(s1, c1);
    let (s3, c3) = alloc.alloc(20); // aligned -> 32, splits [32..96] -> [32..64] + free [64..96]
    assert_eq!((s3, c3), (32, 32));

    // Free everything and verify full tail trim back to 0
    alloc.free(s0, c0);
    alloc.free(s3, c3);
    alloc.free(s2, c2);
    assert_eq!(alloc.used_end, 0);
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
    let dummy_skins = device.create_texture(&::wgpu::TextureDescriptor {
        label: Some("test skins"),
        size: ::wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 8,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: ::wgpu::TextureDimension::D2,
        format: ::wgpu::TextureFormat::Rgba8Unorm,
        usage: ::wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let skin_view = dummy_skins.create_view(&::wgpu::TextureViewDescriptor {
        dimension: Some(::wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let _pipes = SurfacePipelines::build(
        &device,
        &atlas_view,
        &skin_view,
        ::wgpu::TextureFormat::Bgra8Unorm,
        64,
    );
}

#[test]
fn gpu_compute_frustum_culler_executes_and_compacts_draws() {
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
    if limits.max_storage_buffers_per_shader_stage < 4
        || limits.max_compute_invocations_per_workgroup < 64
    {
        return;
    }
    let mut required_limits =
        ::wgpu::Limits::downlevel_defaults().using_resolution(limits.clone());
    required_limits.max_storage_buffers_per_shader_stage =
        limits.max_storage_buffers_per_shader_stage.min(8).max(4);
    required_limits.max_compute_invocations_per_workgroup =
        limits.max_compute_invocations_per_workgroup.min(256).max(64);
    required_limits.max_compute_workgroup_size_x =
        limits.max_compute_workgroup_size_x.min(256).max(64);
    required_limits.max_compute_workgroups_per_dimension =
        limits.max_compute_workgroups_per_dimension.min(65535);
    let Ok((device, queue)) = pollster::block_on(adapter.request_device(
        &::wgpu::DeviceDescriptor {
            label: Some("Cull compute test device"),
            required_features: ::wgpu::Features::empty(),
            required_limits,
        },
        None,
    )) else {
        return;
    };

    let mut culler = GpuFrustumCuller::new(&device, true);
    // Camera at (8, 32, 8) looking North (-Z, yaw = -PI/2, pitch = 0)
    let cam = Camera::new(Vec3::new(8.0, 32.0, 8.0));
    let vp: Mat4 = cam.projection_matrix(16.0 / 9.0).mul(&cam.view_matrix());

    let entries = vec![
        // In front (-Z): chunk (0, -2) -> opaque + cutout
        ArenaChunkEntry {
            key: (0, -2),
            opaque: VertexSpan {
                first_vertex: 0,
                vertex_count: 120,
                capacity_verts: 128,
            },
            cutout: VertexSpan {
                first_vertex: 128,
                vertex_count: 36,
                capacity_verts: 48,
            },
            transparent: VertexSpan::default(),
            min_y: 16.0,
            max_y: 48.0,
            tri_count: 52,
        },
        // Behind camera (+Z): chunk (0, 4) -> must be culled
        ArenaChunkEntry {
            key: (0, 4),
            opaque: VertexSpan {
                first_vertex: 200,
                vertex_count: 90,
                capacity_verts: 96,
            },
            cutout: VertexSpan::default(),
            transparent: VertexSpan::default(),
            min_y: 16.0,
            max_y: 48.0,
            tri_count: 30,
        },
        // In front (-Z): chunk (0, -3) -> opaque only
        ArenaChunkEntry {
            key: (0, -3),
            opaque: VertexSpan {
                first_vertex: 300,
                vertex_count: 60,
                capacity_verts: 64,
            },
            cutout: VertexSpan::default(),
            transparent: VertexSpan::default(),
            min_y: 20.0,
            max_y: 44.0,
            tri_count: 20,
        },
    ];

    let spawn_times = HashMap::new();
    let mut offsets = vec![0.0f32];
    culler.sync_metadata(&device, &queue, &entries, true, false, 0.0, &spawn_times, &mut offsets);

    let readback = device.create_buffer(&::wgpu::BufferDescriptor {
        label: Some("cull counts readback"),
        size: 8,
        usage: ::wgpu::BufferUsages::MAP_READ | ::wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&::wgpu::CommandEncoderDescriptor::default());
    culler.dispatch(&queue, &mut encoder, &vp, entries.len() as u32, false, 0, 0);
    encoder.copy_buffer_to_buffer(&culler.draw_counts, 0, &readback, 0, 8);
    queue.submit(Some(encoder.finish()));

    let slice = readback.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(::wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device.poll(::wgpu::Maintain::Wait);
    rx.recv().unwrap().unwrap();
    let data = slice.get_mapped_range();
    let counts: &[u32] = bytemuck::cast_slice(&data);
    assert_eq!(counts[0], 2, "Expected 2 visible opaque chunks (1 behind camera culled)");
    assert_eq!(counts[1], 1, "Expected 1 visible cutout chunk");
    drop(data);
    readback.unmap();

    // Simulate render distance decrease: remove chunk (0, -3) and re-sync metadata
    let reduced = vec![entries[0], entries[1]];
    culler.sync_metadata(&device, &queue, &reduced, true, false, 0.0, &spawn_times, &mut offsets);
    let mut enc2 = device.create_command_encoder(&::wgpu::CommandEncoderDescriptor::default());
    culler.dispatch(&queue, &mut enc2, &vp, reduced.len() as u32, false, 0, 0);
    enc2.copy_buffer_to_buffer(&culler.draw_counts, 0, &readback, 0, 8);
    queue.submit(Some(enc2.finish()));

    let slice2 = readback.slice(..);
    let (tx2, rx2) = std::sync::mpsc::channel();
    slice2.map_async(::wgpu::MapMode::Read, move |res| {
        let _ = tx2.send(res);
    });
    device.poll(::wgpu::Maintain::Wait);
    rx2.recv().unwrap().unwrap();
    let data2 = slice2.get_mapped_range();
    let counts2: &[u32] = bytemuck::cast_slice(&data2);
    assert_eq!(counts2[0], 1, "Expected 1 visible opaque chunk after render distance shrink");
    assert_eq!(counts2[1], 1, "Expected 1 visible cutout chunk after render distance shrink");
}

#[test]
fn multi_slab_arena_expands_and_evicts_distant_chunks_without_poisoning() {
    use crate::features::meshing::{Triangle, Vertex};
    use super::arena::ChunkVertexArena;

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
    let Ok((device, queue)) = pollster::block_on(adapter.request_device(
        &::wgpu::DeviceDescriptor {
            label: Some("Multi-slab arena test device"),
            required_features: ::wgpu::Features::empty(),
            required_limits: ::wgpu::Limits::downlevel_defaults()
                .using_resolution(adapter.limits()),
        },
        None,
    )) else {
        return;
    };

    let make_tris = |n: usize| -> Vec<Triangle> {
        let v = Vertex::new(Vec3::new(1.0, 10.0, 1.0), (0.0, 0.0), 1.0);
        (0..n)
            .map(|_| Triangle {
                v0: v,
                v1: v,
                v2: v,
                texture: TextureId::Stone,
            })
            .collect()
    };

    // 2 slabs, each capped at 64 vertices (24 * 64 = 1536 bytes).
    // Each 10-triangle chunk = 30 verts -> aligned to 32 verts -> 2 chunks per slab (4 total).
    let mut arena = ChunkVertexArena::new(&device, 24 * 64, 2);
    let mut cache = HashMap::new();
    cache.insert((0, 50), make_tris(10));
    cache.insert((0, 60), make_tris(10));
    cache.insert((0, 10), make_tris(10));
    cache.insert((0, 20), make_tris(10));

    let res1 = arena.upload_dirty_chunks(&device, &queue, &mut cache, &[], Vec3::zero(), None, 16);
    assert_eq!(res1.uploaded.len(), 4);
    assert!(res1.evicted.is_empty());
    assert_eq!(arena.slabs().len(), 2, "Arena should have expanded to 2 slabs");
    assert_eq!(arena.len(), 4);

    // All slabs are full: an even farther chunk (0, 100) must NOT poison the arena with 0 vertices!
    cache.insert((0, 100), make_tris(10));
    let res2 = arena.upload_dirty_chunks(&device, &queue, &mut cache, &[], Vec3::zero(), None, 16);
    assert!(res2.uploaded.is_empty());
    assert!(!arena.contains_key(&(0, 100)), "Deferred far chunk must not poison arena");
    assert!(arena.saturated_dist_sq.is_some());

    // Flying / loading a nearby chunk (0, 1) must evict the farthest chunk (0, 60) and succeed!
    cache.insert((0, 1), make_tris(10));
    let res3 = arena.upload_dirty_chunks(&device, &queue, &mut cache, &[], Vec3::zero(), None, 16);
    assert_eq!(res3.uploaded, vec![((0, 1), 10)]);
    assert_eq!(res3.evicted, vec![(0, 60)]);
    assert!(!arena.contains_key(&(0, 60)));
    assert_eq!(arena.get(&(0, 1)).unwrap().1.opaque.vertex_count, 30);
}

#[test]
fn on_demand_capture_reads_unaligned_bgra_texture_into_xrgb() {
    use super::capture::readback_texture_xrgb;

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
    let Ok((device, queue)) = pollster::block_on(adapter.request_device(
        &::wgpu::DeviceDescriptor {
            label: Some("Capture test device"),
            required_features: ::wgpu::Features::empty(),
            required_limits: ::wgpu::Limits::downlevel_defaults()
                .using_resolution(adapter.limits()),
        },
        None,
    )) else {
        return;
    };

    // Odd dimensions (73x19) exercise WGPU's 256-byte row alignment stripping.
    let (w, h) = (73u32, 19u32);
    let tex = device.create_texture(&::wgpu::TextureDescriptor {
        label: Some("test capture bgra"),
        size: ::wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: ::wgpu::TextureDimension::D2,
        format: ::wgpu::TextureFormat::Bgra8Unorm,
        usage: ::wgpu::TextureUsages::COPY_DST | ::wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for i in 0..(w * h) {
        let r = ((i * 3 + 17) & 0xFF) as u8;
        let g = ((i * 7 + 41) & 0xFF) as u8;
        let b = ((i * 11 + 89) & 0xFF) as u8;
        bgra.extend_from_slice(&[b, g, r, 255]);
    }
    queue.write_texture(
        ::wgpu::ImageCopyTexture {
            texture: &tex,
            mip_level: 0,
            origin: ::wgpu::Origin3d::ZERO,
            aspect: ::wgpu::TextureAspect::All,
        },
        &bgra,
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

    let pixels = readback_texture_xrgb(&device, &queue, &tex, w, h, ::wgpu::TextureFormat::Bgra8Unorm)
        .expect("readback should succeed");
    assert_eq!(pixels.len(), (w * h) as usize);
    for (i, &px) in pixels.iter().enumerate() {
        let idx = i as u32;
        let r = (idx * 3 + 17) & 0xFF;
        let g = (idx * 7 + 41) & 0xFF;
        let b = (idx * 11 + 89) & 0xFF;
        assert_eq!(px, (r << 16) | (g << 8) | b);
    }
}
