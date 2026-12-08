//! GPU compute frustum culling (`@compute @workgroup_size(64)`) producing `DrawIndirect` commands.
//! Supports both `MULTI_DRAW_INDIRECT_COUNT` (compacted atomic draws) and `MULTI_DRAW_INDIRECT`.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};

use crate::core::math::Mat4;
use crate::features::rendering::chunk_spawn_y_offset;

use super::arena::ArenaChunkEntry;

const INITIAL_CHUNK_CAP: usize = 2048;

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub(super) struct CullUniforms {
    pub(super) planes: [[f32; 4]; 6],
    pub(super) chunk_count: u32,
    pub(super) is_occluded: u32,
    pub(super) cam_cx: i32,
    pub(super) cam_cz: i32,
    pub(super) compact_mode: u32,
    pub(super) _pad: [u32; 3],
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub(super) struct ChunkGpuMeta {
    pub(super) aabb_min: [f32; 4],
    pub(super) aabb_max: [f32; 4],
    pub(super) opaque_first: u32,
    pub(super) opaque_count: u32,
    pub(super) cutout_first: u32,
    pub(super) cutout_count: u32,
    pub(super) instance_idx: u32,
    pub(super) chunk_x: i32,
    pub(super) chunk_z: i32,
    pub(super) _pad: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub(super) struct DrawIndirectCmd {
    pub(super) vertex_count: u32,
    pub(super) instance_count: u32,
    pub(super) first_vertex: u32,
    pub(super) first_instance: u32,
}

pub(super) const CULL_SHADER: &str = r#"
struct CullUniforms {
    planes: array<vec4<f32>, 6>,
    chunk_count: u32,
    is_occluded: u32,
    cam_cx: i32,
    cam_cz: i32,
    compact_mode: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

struct ChunkGpuMeta {
    aabb_min: vec4<f32>,
    aabb_max: vec4<f32>,
    opaque_first: u32,
    opaque_count: u32,
    cutout_first: u32,
    cutout_count: u32,
    instance_idx: u32,
    chunk_x: i32,
    chunk_z: i32,
    _pad: u32,
};

struct DrawIndirect {
    vertex_count: u32,
    instance_count: u32,
    first_vertex: u32,
    first_instance: u32,
};

@group(0) @binding(0) var<uniform> cull: CullUniforms;
@group(0) @binding(1) var<storage, read> chunks: array<ChunkGpuMeta>;
@group(0) @binding(2) var<storage, read_write> opaque_cmds: array<DrawIndirect>;
@group(0) @binding(3) var<storage, read_write> cutout_cmds: array<DrawIndirect>;
@group(0) @binding(4) var<storage, read_write> draw_counts: array<atomic<u32>, 2>;

fn aabb_visible(bmin: vec3<f32>, bmax: vec3<f32>) -> bool {
    for (var i = 0u; i < 6u; i = i + 1u) {
        let p = cull.planes[i];
        let px = select(bmin.x, bmax.x, p.x >= 0.0);
        let py = select(bmin.y, bmax.y, p.y >= 0.0);
        let pz = select(bmin.z, bmax.z, p.z >= 0.0);
        if (p.x * px + p.y * py + p.z * pz + p.w < 0.0) {
            return false;
        }
    }
    return true;
}

@compute @workgroup_size(64)
fn cull_chunks(@builtin(global_invocation_id) id: vec3<u32>) {
    let idx = id.x;
    if (idx >= cull.chunk_count) {
        return;
    }

    let m = chunks[idx];
    var visible = false;
    if (cull.is_occluded != 0u) {
        visible = (m.chunk_x == cull.cam_cx) && (m.chunk_z == cull.cam_cz);
    } else if (m.opaque_count > 0u || m.cutout_count > 0u) {
        visible = aabb_visible(m.aabb_min.xyz, m.aabb_max.xyz);
    }

    if (cull.compact_mode != 0u) {
        if (visible) {
            if (m.opaque_count > 0u) {
                let slot = atomicAdd(&draw_counts[0], 1u);
                opaque_cmds[slot] = DrawIndirect(m.opaque_count, 1u, m.opaque_first, m.instance_idx);
            }
            if (m.cutout_count > 0u) {
                let slot = atomicAdd(&draw_counts[1], 1u);
                cutout_cmds[slot] = DrawIndirect(m.cutout_count, 1u, m.cutout_first, m.instance_idx);
            }
        }
    } else {
        let o_inst = select(0u, 1u, visible && m.opaque_count > 0u);
        opaque_cmds[idx] = DrawIndirect(m.opaque_count, o_inst, m.opaque_first, m.instance_idx);
        let c_inst = select(0u, 1u, visible && m.cutout_count > 0u);
        cutout_cmds[idx] = DrawIndirect(m.cutout_count, c_inst, m.cutout_first, m.instance_idx);
    }
}
"#;

/// Extracts the 6 inward Gribb-Hartmann frustum planes from a column-major OpenGL `Mat4`.
pub(super) fn extract_frustum_planes(vp: &Mat4) -> [[f32; 4]; 6] {
    let m = &vp.m;
    [
        [m[3] + m[0], m[7] + m[4], m[11] + m[8], m[15] + m[12]], // Left
        [m[3] - m[0], m[7] - m[4], m[11] - m[8], m[15] - m[12]], // Right
        [m[3] + m[1], m[7] + m[5], m[11] + m[9], m[15] + m[13]], // Bottom
        [m[3] - m[1], m[7] - m[5], m[11] - m[9], m[15] - m[13]], // Top
        [m[3] + m[2], m[7] + m[6], m[11] + m[10], m[15] + m[14]], // Near
        [m[3] - m[2], m[7] - m[6], m[11] - m[10], m[15] - m[14]], // Far
    ]
}

/// GPU compute frustum culler and indirect draw command buffers.
pub(super) struct GpuFrustumCuller {
    pipeline: ::wgpu::ComputePipeline,
    bgl: ::wgpu::BindGroupLayout,
    bind_group: ::wgpu::BindGroup,
    uniform_buf: ::wgpu::Buffer,
    meta_buf: ::wgpu::Buffer,
    pub(super) opaque_cmds: ::wgpu::Buffer,
    pub(super) cutout_cmds: ::wgpu::Buffer,
    pub(super) draw_counts: ::wgpu::Buffer,
    capacity: usize,
    pub(super) use_indirect_count: bool,
    scratch_meta: Vec<ChunkGpuMeta>,
}

fn create_storage_buffers(
    device: &::wgpu::Device,
    capacity: usize,
) -> (::wgpu::Buffer, ::wgpu::Buffer, ::wgpu::Buffer) {
    let meta_buf = device.create_buffer(&::wgpu::BufferDescriptor {
        label: Some("RustCraft cull chunk metadata"),
        size: (capacity * size_of::<ChunkGpuMeta>()) as u64,
        usage: ::wgpu::BufferUsages::STORAGE | ::wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let cmd_size = (capacity * size_of::<DrawIndirectCmd>()) as u64;
    let cmd_usage = ::wgpu::BufferUsages::STORAGE
        | ::wgpu::BufferUsages::INDIRECT
        | ::wgpu::BufferUsages::COPY_SRC;
    let opaque_cmds = device.create_buffer(&::wgpu::BufferDescriptor {
        label: Some("RustCraft opaque indirect cmds"),
        size: cmd_size,
        usage: cmd_usage,
        mapped_at_creation: false,
    });
    let cutout_cmds = device.create_buffer(&::wgpu::BufferDescriptor {
        label: Some("RustCraft cutout indirect cmds"),
        size: cmd_size,
        usage: cmd_usage,
        mapped_at_creation: false,
    });
    (meta_buf, opaque_cmds, cutout_cmds)
}

fn create_cull_bind_group(
    device: &::wgpu::Device,
    bgl: &::wgpu::BindGroupLayout,
    uniform_buf: &::wgpu::Buffer,
    meta_buf: &::wgpu::Buffer,
    opaque_cmds: &::wgpu::Buffer,
    cutout_cmds: &::wgpu::Buffer,
    draw_counts: &::wgpu::Buffer,
) -> ::wgpu::BindGroup {
    device.create_bind_group(&::wgpu::BindGroupDescriptor {
        label: Some("RustCraft compute cull BG"),
        layout: bgl,
        entries: &[
            ::wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            },
            ::wgpu::BindGroupEntry {
                binding: 1,
                resource: meta_buf.as_entire_binding(),
            },
            ::wgpu::BindGroupEntry {
                binding: 2,
                resource: opaque_cmds.as_entire_binding(),
            },
            ::wgpu::BindGroupEntry {
                binding: 3,
                resource: cutout_cmds.as_entire_binding(),
            },
            ::wgpu::BindGroupEntry {
                binding: 4,
                resource: draw_counts.as_entire_binding(),
            },
        ],
    })
}

impl GpuFrustumCuller {
    pub(super) fn new(device: &::wgpu::Device, use_indirect_count: bool) -> Self {
        let shader = device.create_shader_module(::wgpu::ShaderModuleDescriptor {
            label: Some("RustCraft compute frustum cull shader"),
            source: ::wgpu::ShaderSource::Wgsl(CULL_SHADER.into()),
        });
        let bgl = device.create_bind_group_layout(&::wgpu::BindGroupLayoutDescriptor {
            label: Some("RustCraft compute cull BGL"),
            entries: &[
                ::wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ::wgpu::ShaderStages::COMPUTE,
                    ty: ::wgpu::BindingType::Buffer {
                        ty: ::wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ::wgpu::ShaderStages::COMPUTE,
                    ty: ::wgpu::BindingType::Buffer {
                        ty: ::wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ::wgpu::ShaderStages::COMPUTE,
                    ty: ::wgpu::BindingType::Buffer {
                        ty: ::wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ::wgpu::ShaderStages::COMPUTE,
                    ty: ::wgpu::BindingType::Buffer {
                        ty: ::wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                ::wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: ::wgpu::ShaderStages::COMPUTE,
                    ty: ::wgpu::BindingType::Buffer {
                        ty: ::wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&::wgpu::PipelineLayoutDescriptor {
            label: Some("RustCraft compute cull PL"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_compute_pipeline(&::wgpu::ComputePipelineDescriptor {
            label: Some("RustCraft compute cull pipeline"),
            layout: Some(&pl),
            module: &shader,
            entry_point: "cull_chunks",
        });

        let uniform_buf = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some("RustCraft cull uniforms"),
            size: size_of::<CullUniforms>() as u64,
            usage: ::wgpu::BufferUsages::UNIFORM | ::wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let draw_counts = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some("RustCraft indirect draw counts"),
            size: 8,
            usage: ::wgpu::BufferUsages::STORAGE
                | ::wgpu::BufferUsages::INDIRECT
                | ::wgpu::BufferUsages::COPY_DST
                | ::wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let (meta_buf, opaque_cmds, cutout_cmds) =
            create_storage_buffers(device, INITIAL_CHUNK_CAP);
        let bind_group = create_cull_bind_group(
            device,
            &bgl,
            &uniform_buf,
            &meta_buf,
            &opaque_cmds,
            &cutout_cmds,
            &draw_counts,
        );

        Self {
            pipeline,
            bgl,
            bind_group,
            uniform_buf,
            meta_buf,
            opaque_cmds,
            cutout_cmds,
            draw_counts,
            capacity: INITIAL_CHUNK_CAP,
            use_indirect_count,
            scratch_meta: Vec::with_capacity(512),
        }
    }

    /// Uploads dense chunk metadata when dirty or when chunk spawn animations are active.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sync_metadata(
        &mut self,
        device: &::wgpu::Device,
        queue: &::wgpu::Queue,
        entries: &[ArenaChunkEntry],
        force_upload: bool,
        chunk_anim: bool,
        total_time: f32,
        spawn_times: &HashMap<(i32, i32), f32>,
        all_offsets: &mut Vec<f32>,
    ) {
        let animating = chunk_anim && !spawn_times.is_empty();
        if !force_upload && !animating {
            return;
        }
        if entries.len() > self.capacity {
            let new_cap = entries.len().next_power_of_two();
            let (meta_buf, opaque_cmds, cutout_cmds) = create_storage_buffers(device, new_cap);
            self.bind_group = create_cull_bind_group(
                device,
                &self.bgl,
                &self.uniform_buf,
                &meta_buf,
                &opaque_cmds,
                &cutout_cmds,
                &self.draw_counts,
            );
            self.meta_buf = meta_buf;
            self.opaque_cmds = opaque_cmds;
            self.cutout_cmds = cutout_cmds;
            self.capacity = new_cap;
        }
        if entries.is_empty() {
            return;
        }

        self.scratch_meta.clear();
        self.scratch_meta.reserve(entries.len());
        for e in entries {
            let y_off = if animating {
                match spawn_times.get(&e.key) {
                    Some(&t) => chunk_spawn_y_offset(true, total_time, t),
                    None => 0.0,
                }
            } else {
                0.0
            };
            let instance_idx = if y_off == 0.0 {
                0
            } else {
                let idx = all_offsets.len() as u32;
                all_offsets.push(y_off);
                idx
            };
            let min_x = e.key.0 as f32 * 16.0;
            let min_z = e.key.1 as f32 * 16.0;
            self.scratch_meta.push(ChunkGpuMeta {
                aabb_min: [min_x, e.min_y + y_off, min_z, 0.0],
                aabb_max: [min_x + 16.0, e.max_y + y_off, min_z + 16.0, 0.0],
                opaque_first: e.opaque.first_vertex,
                opaque_count: e.opaque.vertex_count,
                cutout_first: e.cutout.first_vertex,
                cutout_count: e.cutout.vertex_count,
                instance_idx,
                chunk_x: e.key.0,
                chunk_z: e.key.1,
                _pad: 0,
            });
        }
        queue.write_buffer(&self.meta_buf, 0, bytemuck::cast_slice(&self.scratch_meta));
    }

    /// Dispatches the compute frustum culling pass into `encoder`.
    pub(super) fn dispatch(
        &self,
        queue: &::wgpu::Queue,
        encoder: &mut ::wgpu::CommandEncoder,
        view_proj: &Mat4,
        chunk_count: u32,
        is_occluded: bool,
        cam_cx: i32,
        cam_cz: i32,
    ) {
        if chunk_count == 0 {
            return;
        }
        let uniforms = CullUniforms {
            planes: extract_frustum_planes(view_proj),
            chunk_count,
            is_occluded: if is_occluded { 1 } else { 0 },
            cam_cx,
            cam_cz,
            compact_mode: if self.use_indirect_count { 1 } else { 0 },
            _pad: [0; 3],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));
        if self.use_indirect_count {
            encoder.clear_buffer(&self.draw_counts, 0, Some(8));
        }
        let mut cpass = encoder.begin_compute_pass(&::wgpu::ComputePassDescriptor {
            label: Some("RustCraft GPU frustum cull"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&self.pipeline);
        cpass.set_bind_group(0, &self.bind_group, &[]);
        cpass.dispatch_workgroups(chunk_count.div_ceil(64), 1, 1);
    }
}
