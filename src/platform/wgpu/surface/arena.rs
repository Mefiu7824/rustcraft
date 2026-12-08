//! Multi-slab VRAM vertex arena (`ChunkVertexArena`) with free-list sub-allocation and distance eviction.
//! Scales across multiple 256 MB `wgpu::Buffer` slabs (up to 3 GB VRAM) and evicts farthest chunks when full
//! instead of ever dropping or poisoning closer chunks at extreme render distances (RD 64–128).

use std::collections::HashMap;

use rayon::prelude::*;

use crate::core::math::Vec3;
use crate::features::meshing::Triangle;
use crate::features::rendering::atlas::TextureRenderPass;
use crate::features::rendering::software::FrustumPlanes;

use super::super::types::{GpuVertex, VulkanContext};

const INITIAL_SLAB_VERTS: u32 = 524_288; // ~12 MB initial per slab

/// Contiguous vertex allocation inside an [`ArenaSlab`].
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

/// GPU-resident chunk entry referencing sub-allocated spans inside a specific [`ArenaSlab`].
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

/// Result of a per-frame dirty chunk upload batch.
pub(super) struct UploadBatchResult {
    pub(super) uploaded: Vec<((i32, i32), u32)>,
    pub(super) evicted: Vec<(i32, i32)>,
}

/// Pure free-list span allocator (in vertex units), unit-testable without a GPU device.
#[derive(Clone, Default)]
pub(super) struct SpanAllocator {
    free: Vec<(u32, u32)>, // sorted by start: (first_vertex, length)
    pub(super) used_end: u32,
}

impl SpanAllocator {
    pub(super) fn clear(&mut self) {
        self.free.clear();
        self.used_end = 0;
    }

    #[inline]
    fn align16(count: u32) -> u32 {
        (count + 15) & !15
    }

    /// Checks non-destructively whether 3 spans `(c0, c1, c2)` can all be allocated within `max_verts`.
    pub(super) fn can_alloc_triple(&self, c0: u32, c1: u32, c2: u32, max_verts: u32) -> bool {
        let mut sim = self.clone();
        for c in [c0, c1, c2] {
            if c == 0 {
                continue;
            }
            let (first, cap) = sim.alloc(c);
            if first.saturating_add(cap) > max_verts {
                return false;
            }
        }
        true
    }

    pub(super) fn alloc(&mut self, count: u32) -> (u32, u32) {
        if count == 0 {
            return (0, 0);
        }
        let aligned = Self::align16(count);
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

        if pos + 1 < self.free.len() {
            let (s0, l0) = self.free[pos];
            let (s1, l1) = self.free[pos + 1];
            if s0 + l0 == s1 {
                self.free[pos] = (s0, l0 + l1);
                self.free.remove(pos + 1);
            }
        }
        if pos > 0 {
            let (s0, l0) = self.free[pos - 1];
            let (s1, l1) = self.free[pos];
            if s0 + l0 == s1 {
                self.free[pos - 1] = (s0, l0 + l1);
                self.free.remove(pos);
            }
        }
        if let Some(&(s, l)) = self.free.last() {
            if s + l == self.used_end {
                self.used_end = s;
                self.free.pop();
            }
        }
    }
}

/// One growable GPU vertex buffer slab inside [`ChunkVertexArena`].
pub(super) struct ArenaSlab {
    buffer: ::wgpu::Buffer,
    capacity_verts: u32,
    max_capacity_verts: u32,
    allocator: SpanAllocator,
    pub(super) entries: Vec<ArenaChunkEntry>,
    key_to_slot: HashMap<(i32, i32), usize>,
    pub(super) dirty_meta: bool,
}

impl ArenaSlab {
    fn new(device: &::wgpu::Device, max_capacity_verts: u32, slab_idx: usize) -> Self {
        let vert_bytes = size_of::<GpuVertex>() as u64;
        let capacity_verts = INITIAL_SLAB_VERTS.min(max_capacity_verts).max(64.min(max_capacity_verts));
        let buffer = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some(&format!("RustCraft chunk mega-buffer slab {slab_idx}")),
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
    pub(super) fn get(&self, key: &(i32, i32)) -> Option<&ArenaChunkEntry> {
        self.key_to_slot.get(key).map(|&slot| &self.entries[slot])
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.key_to_slot.clear();
        self.allocator.clear();
        self.dirty_meta = true;
    }

    fn remove(&mut self, key: &(i32, i32)) -> Option<u32> {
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
        slab_idx: usize,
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
            label: Some(&format!("RustCraft chunk mega-buffer slab {slab_idx}")),
            size: (new_cap as u64) * vert_bytes,
            usage: ::wgpu::BufferUsages::VERTEX
                | ::wgpu::BufferUsages::COPY_DST
                | ::wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let copy_bytes = (self.allocator.used_end.min(self.capacity_verts) as u64) * vert_bytes;
        if copy_bytes > 0 {
            let mut enc = device.create_command_encoder(&::wgpu::CommandEncoderDescriptor {
                label: Some("RustCraft arena slab grow copy"),
            });
            enc.copy_buffer_to_buffer(&self.buffer, 0, &new_buf, 0, copy_bytes);
            queue.submit(Some(enc.finish()));
        }
        self.buffer = new_buf;
        self.capacity_verts = new_cap;
        true
    }

    fn can_fit_chunk(&self, key: &(i32, i32), o_len: u32, c_len: u32, t_len: u32) -> bool {
        if let Some(&slot) = self.key_to_slot.get(key) {
            let e = self.entries[slot];
            let need_o = if o_len <= e.opaque.capacity_verts { 0 } else { o_len };
            let need_c = if c_len <= e.cutout.capacity_verts { 0 } else { c_len };
            let need_t = if t_len <= e.transparent.capacity_verts { 0 } else { t_len };
            self.allocator
                .can_alloc_triple(need_o, need_c, need_t, self.max_capacity_verts)
        } else {
            self.allocator
                .can_alloc_triple(o_len, c_len, t_len, self.max_capacity_verts)
        }
    }

    fn write_span(
        &mut self,
        device: &::wgpu::Device,
        queue: &::wgpu::Queue,
        existing: VertexSpan,
        verts: &[GpuVertex],
        slab_idx: usize,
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
            let ok = self.ensure_capacity(device, queue, first + cap, slab_idx);
            debug_assert!(ok, "can_fit_chunk pre-validated slab capacity");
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

    fn upsert_packed(&mut self, device: &::wgpu::Device, queue: &::wgpu::Queue, p: &PackedArenaChunk, slab_idx: usize) {
        let existing = self.key_to_slot.get(&p.key).map(|&s| self.entries[s]);
        let (old_o, old_c, old_t) = match existing {
            Some(e) => (e.opaque, e.cutout, e.transparent),
            None => (VertexSpan::default(), VertexSpan::default(), VertexSpan::default()),
        };
        let opaque = self.write_span(device, queue, old_o, &p.opaque, slab_idx);
        let cutout = self.write_span(device, queue, old_c, &p.cutout, slab_idx);
        let transparent = self.write_span(device, queue, old_t, &p.trans, slab_idx);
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

/// Multi-slab GPU chunk storage scaling across multiple 256 MB buffers with farthest-chunk eviction.
pub(super) struct ChunkVertexArena {
    slabs: Vec<ArenaSlab>,
    slab_max_verts: u32,
    max_slabs: usize,
    key_to_slab: HashMap<(i32, i32), usize>,
    /// Set only when all `max_slabs` are full; prevents re-meshing chunks farther than the VRAM horizon.
    pub(super) saturated_dist_sq: Option<i64>,
}

impl ChunkVertexArena {
    pub(super) fn new(device: &::wgpu::Device, slab_max_bytes: u64, max_slabs: usize) -> Self {
        let vert_bytes = size_of::<GpuVertex>() as u64;
        let slab_max_verts = ((slab_max_bytes / vert_bytes).min(u32::MAX as u64)) as u32;
        let max_slabs = max_slabs.max(1);
        let first_slab = ArenaSlab::new(device, slab_max_verts, 0);
        Self {
            slabs: vec![first_slab],
            slab_max_verts,
            max_slabs,
            key_to_slab: HashMap::with_capacity(1024),
            saturated_dist_sq: None,
        }
    }

    #[inline(always)]
    pub(super) fn slabs(&self) -> &[ArenaSlab] {
        &self.slabs
    }

    #[inline(always)]
    pub(super) fn slabs_mut(&mut self) -> &mut [ArenaSlab] {
        &mut self.slabs
    }

    #[inline(always)]
    pub(super) fn len(&self) -> usize {
        self.key_to_slab.len()
    }

    #[inline(always)]
    pub(super) fn contains_key(&self, key: &(i32, i32)) -> bool {
        self.key_to_slab.contains_key(key)
    }

    #[inline(always)]
    pub(super) fn get(&self, key: &(i32, i32)) -> Option<(usize, &ArenaChunkEntry)> {
        let &slab_idx = self.key_to_slab.get(key)?;
        self.slabs[slab_idx].get(key).map(|e| (slab_idx, e))
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &(i32, i32)> {
        self.key_to_slab.keys()
    }

    pub(super) fn mark_all_dirty(&mut self) {
        for s in &mut self.slabs {
            s.dirty_meta = true;
        }
    }

    pub(super) fn clear(&mut self) {
        self.slabs.truncate(1);
        self.slabs[0].clear();
        self.key_to_slab.clear();
        self.saturated_dist_sq = None;
    }

    pub(super) fn remove(&mut self, key: &(i32, i32)) -> Option<u32> {
        let slab_idx = self.key_to_slab.remove(key)?;
        self.saturated_dist_sq = None;
        self.slabs[slab_idx].remove(key)
    }

    /// Recomputes the current farthest resident chunk distance when saturated so player movement
    /// immediately opens horizon headroom in the travel direction.
    pub(super) fn refresh_saturation_horizon(&mut self, cam_cx: i32, cam_cz: i32) {
        if self.saturated_dist_sq.is_some() {
            self.saturated_dist_sq = self
                .find_farthest_chunk(cam_cx, cam_cz)
                .map(|(_, _, d_sq)| d_sq);
        }
    }

    fn find_farthest_chunk(&self, cam_cx: i32, cam_cz: i32) -> Option<(usize, (i32, i32), i64)> {
        let mut best: Option<(usize, (i32, i32), i64)> = None;
        for (s_idx, slab) in self.slabs.iter().enumerate() {
            for e in &slab.entries {
                let dx = (e.key.0 - cam_cx) as i64;
                let dz = (e.key.1 - cam_cz) as i64;
                let d_sq = dx * dx + dz * dz;
                if best.map_or(true, |(_, _, b_sq)| d_sq > b_sq) {
                    best = Some((s_idx, e.key, d_sq));
                }
            }
        }
        best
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
    ) -> UploadBatchResult {
        for key in unloaded_keys {
            self.remove(key);
        }
        if mesh_cache.is_empty() {
            return UploadBatchResult {
                uploaded: Vec::new(),
                evicted: Vec::new(),
            };
        }

        let cam_cx = (camera_pos.x / 16.0).floor() as i32;
        let cam_cz = (camera_pos.z / 16.0).floor() as i32;
        let prio_fn = |&(cx, cz): &(i32, i32)| {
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
        };

        let mut keys: Vec<(i32, i32)> = mesh_cache.keys().copied().collect();
        if keys.len() > max_uploads {
            keys.select_nth_unstable_by_key(max_uploads, prio_fn);
            keys.truncate(max_uploads);
        }
        keys.sort_unstable_by_key(prio_fn);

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

        let mut uploaded = Vec::with_capacity(packed.len());
        let mut evicted = Vec::new();

        for p in packed {
            let o_len = p.opaque.len() as u32;
            let c_len = p.cutout.len() as u32;
            let t_len = p.trans.len() as u32;

            // Empty chunk (e.g. all air) needs 0 VRAM — store in slab 0 or remove if empty.
            if o_len == 0 && c_len == 0 && t_len == 0 {
                let target_slab = self.key_to_slab.get(&p.key).copied().unwrap_or(0);
                self.slabs[target_slab].upsert_packed(device, queue, &p, target_slab);
                self.key_to_slab.insert(p.key, target_slab);
                uploaded.push((p.key, 0));
                continue;
            }

            // 1. Try existing slab if already resident
            if let Some(&cur_slab) = self.key_to_slab.get(&p.key) {
                if self.slabs[cur_slab].can_fit_chunk(&p.key, o_len, c_len, t_len) {
                    self.slabs[cur_slab].upsert_packed(device, queue, &p, cur_slab);
                    uploaded.push((p.key, p.tri_count));
                    continue;
                }
                // Free from old slab before migrating to another slab
                self.slabs[cur_slab].remove(&p.key);
                self.key_to_slab.remove(&p.key);
            }

            // 2. Try any existing slab with free space
            if let Some(fit_slab) = (0..self.slabs.len())
                .find(|&s| self.slabs[s].can_fit_chunk(&p.key, o_len, c_len, t_len))
            {
                self.slabs[fit_slab].upsert_packed(device, queue, &p, fit_slab);
                self.key_to_slab.insert(p.key, fit_slab);
                uploaded.push((p.key, p.tri_count));
                continue;
            }

            // 3. Allocate a new 256 MB slab if under `max_slabs`
            if self.slabs.len() < self.max_slabs {
                let new_idx = self.slabs.len();
                let mut new_slab = ArenaSlab::new(device, self.slab_max_verts, new_idx);
                if new_slab.can_fit_chunk(&p.key, o_len, c_len, t_len) {
                    new_slab.upsert_packed(device, queue, &p, new_idx);
                    self.slabs.push(new_slab);
                    self.key_to_slab.insert(p.key, new_idx);
                    self.saturated_dist_sq = None;
                    uploaded.push((p.key, p.tri_count));
                    continue;
                }
            }

            // 4. All slabs full: evict farthest resident chunk(s) if `p` is closer to the player!
            let dx = (p.key.0 - cam_cx) as i64;
            let dz = (p.key.1 - cam_cz) as i64;
            let new_d_sq = dx * dx + dz * dz;
            let mut placed = false;
            for _ in 0..6 {
                let Some((far_slab, far_key, far_d_sq)) = self.find_farthest_chunk(cam_cx, cam_cz)
                else {
                    break;
                };
                if far_d_sq <= new_d_sq + 32 {
                    self.saturated_dist_sq = Some(far_d_sq);
                    break;
                }
                self.slabs[far_slab].remove(&far_key);
                self.key_to_slab.remove(&far_key);
                evicted.push(far_key);
                if self.slabs[far_slab].can_fit_chunk(&p.key, o_len, c_len, t_len) {
                    self.slabs[far_slab].upsert_packed(device, queue, &p, far_slab);
                    self.key_to_slab.insert(p.key, far_slab);
                    if let Some((_, _, next_far)) = self.find_farthest_chunk(cam_cx, cam_cz) {
                        self.saturated_dist_sq = Some(next_far);
                    }
                    uploaded.push((p.key, p.tri_count));
                    placed = true;
                    break;
                }
            }
            if !placed && self.saturated_dist_sq.is_none() {
                if let Some((_, _, far_d_sq)) = self.find_farthest_chunk(cam_cx, cam_cz) {
                    self.saturated_dist_sq = Some(far_d_sq);
                }
            }
        }

        UploadBatchResult { uploaded, evicted }
    }
}
