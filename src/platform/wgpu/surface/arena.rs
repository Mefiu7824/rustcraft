//! Single-buffer VRAM vertex arena (`ChunkVertexArena`) with free-list sub-allocation and GPU-side growth.
//! Stores opaque, cutout, and transparent chunk meshes in one `wgpu::Buffer` for zero-rebind MDI rendering.

use std::collections::HashMap;

use rayon::prelude::*;

use crate::core::math::Vec3;
use crate::features::meshing::Triangle;
use crate::features::rendering::atlas::TextureRenderPass;
use crate::features::rendering::software::FrustumPlanes;

use super::super::types::{GpuVertex, VulkanContext};

const INITIAL_CAPACITY_VERTS: u32 = 524_288; // ~12 MB of 24-byte GpuVertex

/// Contiguous vertex allocation inside [`ChunkVertexArena`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct VertexSpan {
    pub(super) first_vertex: u32,
    pub(super) vertex_count: u32,
    pub(super) capacity_verts: u32,
}

impl VertexSpan {
    #[inline(always)]
    pub(super) fn is_empty(&self) -> bool {
        self.vertex_count == 0
    }
}

/// GPU-resident chunk entry referencing sub-allocated spans inside [`ChunkVertexArena`].
#[derive(Copy, Clone, Debug)]
pub(super) struct ArenaChunkEntry {
    pub(super) key: (i32, i32),
    pub(super) opaque: VertexSpan,
    pub(super) cutout: VertexSpan,
    pub(super) transparent: VertexSpan,
    pub(super) min_y: f32,
    pub(super) max_y: f32,
    pub(super) tri_count: u32,
}

/// Pure free-list span allocator (in vertex units), unit-testable without a GPU device.
#[derive(Default)]
pub(super) struct SpanAllocator {
    free: Vec<(u32, u32)>, // sorted by start: (first_vertex, length)
    pub(super) used_end: u32,
}

impl SpanAllocator {
    pub(super) fn clear(&mut self) {
        self.free.clear();
        self.used_end = 0;
    }

    pub(super) fn alloc(&mut self, count: u32) -> (u32, u32) {
        if count == 0 {
            return (0, 0);
        }
        // Round up to 16-vertex granularity to reduce fragmentation on small chunk edits.
        let aligned = (count + 15) & !15;
        for idx in 0..self.free.len() {
            let (start, len) = self.free[idx];
            if len >= aligned {
                if len - aligned >= 32 {
                    self.free[idx] = (start + aligned, len - aligned);
                    return (start, aligned);
                } else {
                    self.free.remove(idx);
                    return (start, len);
                }
            }
        }
        let start = self.used_end;
        self.used_end = self.used_end.saturating_add(aligned);
        (start, aligned)
    }

    pub(super) fn free(&mut self, start: u32, len: u32) {
        if len == 0 {
            return;
        }
        let pos = self.free.partition_point(|&(s, _)| s < start);
        self.free.insert(pos, (start, len));

        // Coalesce with next span
        if pos + 1 < self.free.len() {
            let (s0, l0) = self.free[pos];
            let (s1, l1) = self.free[pos + 1];
            if s0 + l0 == s1 {
                self.free[pos] = (s0, l0 + l1);
                self.free.remove(pos + 1);
            }
        }
        // Coalesce with previous span
        if pos > 0 {
            let (s0, l0) = self.free[pos - 1];
            let (s1, l1) = self.free[pos];
            if s0 + l0 == s1 {
                self.free[pos - 1] = (s0, l0 + l1);
                self.free.remove(pos);
            }
        }
        // Trim tail if free span reaches `used_end`
        if let Some(&(s, l)) = self.free.last() {
            if s + l == self.used_end {
                self.used_end = s;
                self.free.pop();
            }
        }
    }
}

struct PackedArenaChunk {
    key: (i32, i32),
    tri_count: u32,
    min_y: f32,
    max_y: f32,
    opaque: Vec<GpuVertex>,
    cutout: Vec<GpuVertex>,
    trans: Vec<GpuVertex>,
}

#[inline]
fn pack_vertex(v: &crate::features::meshing::Vertex, layer: u32) -> GpuVertex {
    GpuVertex {
        position: [v.pos.x, v.pos.y, v.pos.z],
        uv: [
            (v.uv.0 * 255.0).clamp(0.0, 255.0) as u8,
            (v.uv.1 * 255.0).clamp(0.0, 255.0) as u8,
        ],
        _pad: [0, 0],
        light: [
            (v.ao * 255.0).clamp(0.0, 255.0) as u8,
            (v.sky_light * 255.0).clamp(0.0, 255.0) as u8,
            (v.block_light * 255.0).clamp(0.0, 255.0) as u8,
            0,
        ],
        texture_layer: layer,
    }
}

/// Dense chunk storage backed by a single growable GPU vertex buffer.
pub(super) struct ChunkVertexArena {
    buffer: ::wgpu::Buffer,
    capacity_verts: u32,
    max_capacity_verts: u32,
    allocator: SpanAllocator,
    entries: Vec<ArenaChunkEntry>,
    key_to_slot: HashMap<(i32, i32), usize>,
    pub(super) dirty_meta: bool,
}

impl ChunkVertexArena {
    pub(super) fn new(device: &::wgpu::Device, max_buffer_size: u64) -> Self {
        let vert_bytes = size_of::<GpuVertex>() as u64;
        let max_capacity_verts = ((max_buffer_size / vert_bytes).min(u32::MAX as u64)) as u32;
        let capacity_verts = INITIAL_CAPACITY_VERTS.min(max_capacity_verts).max(4096);
        let buffer = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some("RustCraft chunk mega-buffer"),
            size: (capacity_verts as u64) * vert_bytes,
            usage: ::wgpu::BufferUsages::VERTEX
                | ::wgpu::BufferUsages::COPY_DST
                | ::wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            capacity_verts,
            max_capacity_verts,
            allocator: SpanAllocator::default(),
            entries: Vec::with_capacity(512),
            key_to_slot: HashMap::with_capacity(512),
            dirty_meta: true,
        }
    }

    #[inline(always)]
    pub(super) fn buffer(&self) -> &::wgpu::Buffer {
        &self.buffer
    }

    #[inline(always)]
    pub(super) fn entries(&self) -> &[ArenaChunkEntry] {
        &self.entries
    }

    #[inline(always)]
    pub(super) fn contains_key(&self, key: &(i32, i32)) -> bool {
        self.key_to_slot.contains_key(key)
    }

    #[inline(always)]
    pub(super) fn get(&self, key: &(i32, i32)) -> Option<&ArenaChunkEntry> {
        self.key_to_slot.get(key).map(|&idx| &self.entries[idx])
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &(i32, i32)> {
        self.key_to_slot.keys()
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.key_to_slot.clear();
        self.allocator.clear();
        self.dirty_meta = true;
    }

    pub(super) fn remove(&mut self, key: &(i32, i32)) -> Option<u32> {
        let slot = self.key_to_slot.remove(key)?;
        let removed = self.entries.swap_remove(slot);
        if slot < self.entries.len() {
            let moved_key = self.entries[slot].key;
            self.key_to_slot.insert(moved_key, slot);
        }
        self.allocator
            .free(removed.opaque.first_vertex, removed.opaque.capacity_verts);
        self.allocator
            .free(removed.cutout.first_vertex, removed.cutout.capacity_verts);
        self.allocator.free(
            removed.transparent.first_vertex,
            removed.transparent.capacity_verts,
        );
        self.dirty_meta = true;
        Some(removed.tri_count)
    }

    fn ensure_capacity(
        &mut self,
        device: &::wgpu::Device,
        queue: &::wgpu::Queue,
        required_verts: u32,
    ) -> bool {
        if required_verts <= self.capacity_verts {
            return true;
        }
        if required_verts > self.max_capacity_verts {
            return false;
        }
        let mut new_cap = self.capacity_verts;
        while new_cap < required_verts {
            new_cap = new_cap.saturating_mul(2).min(self.max_capacity_verts);
        }
        let vert_bytes = size_of::<GpuVertex>() as u64;
        let new_buf = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some("RustCraft chunk mega-buffer"),
            size: (new_cap as u64) * vert_bytes,
            usage: ::wgpu::BufferUsages::VERTEX
                | ::wgpu::BufferUsages::COPY_DST
                | ::wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let copy_bytes = (self.allocator.used_end.min(self.capacity_verts) as u64) * vert_bytes;
        if copy_bytes > 0 {
            let mut enc = device.create_command_encoder(&::wgpu::CommandEncoderDescriptor {
                label: Some("RustCraft arena grow copy"),
            });
            enc.copy_buffer_to_buffer(&self.buffer, 0, &new_buf, 0, copy_bytes);
            queue.submit(Some(enc.finish()));
        }
        self.buffer = new_buf;
        self.capacity_verts = new_cap;
        true
    }

    fn upload_span(
        &mut self,
        device: &::wgpu::Device,
        queue: &::wgpu::Queue,
        existing: VertexSpan,
        verts: &[GpuVertex],
    ) -> VertexSpan {
        if verts.is_empty() {
            self.allocator
                .free(existing.first_vertex, existing.capacity_verts);
            return VertexSpan::default();
        }
        let count = verts.len() as u32;
        let span = if count <= existing.capacity_verts {
            VertexSpan {
                first_vertex: existing.first_vertex,
                vertex_count: count,
                capacity_verts: existing.capacity_verts,
            }
        } else {
            self.allocator
                .free(existing.first_vertex, existing.capacity_verts);
            let (first, cap) = self.allocator.alloc(count);
            if !self.ensure_capacity(device, queue, first + cap) {
                self.allocator.free(first, cap);
                return VertexSpan::default();
            }
            VertexSpan {
                first_vertex: first,
                vertex_count: count,
                capacity_verts: cap,
            }
        };
        let byte_offset = (span.first_vertex as u64) * (size_of::<GpuVertex>() as u64);
        queue.write_buffer(&self.buffer, byte_offset, bytemuck::cast_slice(verts));
        span
    }

    /// Uploads up to `max_uploads` highest-priority dirty chunks (near player & in-frustum first).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn upload_dirty_chunks(
        &mut self,
        device: &::wgpu::Device,
        queue: &::wgpu::Queue,
        mesh_cache: &mut HashMap<(i32, i32), Vec<Triangle>>,
        unloaded_keys: &[(i32, i32)],
        camera_pos: Vec3,
        frustum: Option<&FrustumPlanes>,
        max_uploads: usize,
    ) -> Vec<((i32, i32), u32)> {
        for key in unloaded_keys {
            self.remove(key);
        }
        if mesh_cache.is_empty() {
            return Vec::new();
        }

        let mut keys: Vec<(i32, i32)> = mesh_cache.keys().copied().collect();
        if keys.len() > max_uploads {
            let cam_cx = (camera_pos.x / 16.0).floor() as i32;
            let cam_cz = (camera_pos.z / 16.0).floor() as i32;
            keys.select_nth_unstable_by_key(max_uploads, |&(cx, cz)| {
                let dx = (cx - cam_cx) as i64;
                let dz = (cz - cam_cz) as i64;
                let d_sq = dx * dx + dz * dz;
                let tier = if d_sq <= 9 {
                    0u8
                } else if frustum.map_or(true, |f| f.chunk_visible((cx, cz))) {
                    1u8
                } else {
                    2u8
                };
                (tier, d_sq)
            });
            keys.truncate(max_uploads);
        }

        let batch: Vec<((i32, i32), Vec<Triangle>)> = keys
            .into_iter()
            .filter_map(|k| mesh_cache.remove(&k).map(|tris| (k, tris)))
            .collect();

        let packed: Vec<PackedArenaChunk> = batch
            .into_par_iter()
            .map(|(key, triangles)| {
                let tri_count = triangles.len() as u32;
                let mut opaque = Vec::with_capacity(triangles.len() * 3);
                let mut cutout = Vec::new();
                let mut trans = Vec::new();
                let mut min_y = f32::INFINITY;
                let mut max_y = f32::NEG_INFINITY;

                for tri in &triangles {
                    min_y = min_y.min(tri.v0.pos.y).min(tri.v1.pos.y).min(tri.v2.pos.y);
                    max_y = max_y.max(tri.v0.pos.y).max(tri.v1.pos.y).max(tri.v2.pos.y);
                    let layer = VulkanContext::texture_layer(tri.texture);
                    let dest = match tri.texture.render_pass() {
                        TextureRenderPass::Transparent => &mut trans,
                        TextureRenderPass::Cutout => &mut cutout,
                        TextureRenderPass::Opaque => &mut opaque,
                    };
                    dest.push(pack_vertex(&tri.v0, layer));
                    dest.push(pack_vertex(&tri.v1, layer));
                    dest.push(pack_vertex(&tri.v2, layer));
                }
                if !min_y.is_finite() {
                    min_y = 0.0;
                    max_y = 0.0;
                }
                PackedArenaChunk {
                    key,
                    tri_count,
                    min_y,
                    max_y,
                    opaque,
                    cutout,
                    trans,
                }
            })
            .collect();

        let mut results = Vec::with_capacity(packed.len());
        for p in packed {
            results.push((p.key, p.tri_count));
            let existing = self
                .key_to_slot
                .get(&p.key)
                .map(|&slot| self.entries[slot]);
            let (old_o, old_c, old_t) = match existing {
                Some(e) => (e.opaque, e.cutout, e.transparent),
                None => (
                    VertexSpan::default(),
                    VertexSpan::default(),
                    VertexSpan::default(),
                ),
            };
            let opaque = self.upload_span(device, queue, old_o, &p.opaque);
            let cutout = self.upload_span(device, queue, old_c, &p.cutout);
            let transparent = self.upload_span(device, queue, old_t, &p.trans);
            let entry = ArenaChunkEntry {
                key: p.key,
                opaque,
                cutout,
                transparent,
                min_y: p.min_y,
                max_y: p.max_y,
                tri_count: p.tri_count,
            };
            if let Some(&slot) = self.key_to_slot.get(&p.key) {
                self.entries[slot] = entry;
            } else {
                let slot = self.entries.len();
                self.entries.push(entry);
                self.key_to_slot.insert(p.key, slot);
            }
            self.dirty_meta = true;
        }
        results
    }
}
