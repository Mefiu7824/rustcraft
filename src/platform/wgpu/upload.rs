//! Chunk mesh partitioning into opaque/cutout/transparent GPU vertex buffers.
//! Consumes staged CPU `Vec<Triangle>` meshes on upload so CPU RAM is released immediately.

use std::collections::HashMap;

use rayon::prelude::*;

use crate::core::math::Vec3;
use crate::features::meshing::{Triangle, Vertex};
use crate::features::rendering::atlas::TextureRenderPass;

use super::types::{GpuChunk, GpuVertex, VulkanContext};

struct PackedChunk {
    key: (i32, i32),
    tri_count: u32,
    opaque: Vec<GpuVertex>,
    cutout: Vec<GpuVertex>,
    trans: Vec<GpuVertex>,
}

#[inline]
fn pack_gpu_vertex(v: &Vertex, texture_layer: u32) -> GpuVertex {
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
        texture_layer,
    }
}

impl VulkanContext {
    /// Drops all cached GPU chunk vertex buffers (e.g. on world reload).
    pub fn clear_chunk_buffers(&mut self) {
        self.chunk_buffers.clear();
        self.portal_chunk_buffers.clear();
    }

    /// O(1) swap of active and portal GPU chunk buffer maps on seamless dimension crossing.
    pub fn swap_dimension_buffers(&mut self) {
        std::mem::swap(&mut self.chunk_buffers, &mut self.portal_chunk_buffers);
    }

    pub(super) fn upload_dirty_chunks(
        &mut self,
        mesh_cache: &mut HashMap<(i32, i32), Vec<Triangle>>,
        unloaded_keys: &[(i32, i32)],
        camera_pos: Vec3,
    ) -> Vec<((i32, i32), u32)> {
        upload_chunks_into(
            &self.device,
            &self.queue,
            &mut self.chunk_buffers,
            mesh_cache,
            unloaded_keys,
            camera_pos,
        )
    }

    pub(super) fn upload_portal_dirty_chunks(
        &mut self,
        mesh_cache: &mut HashMap<(i32, i32), Vec<Triangle>>,
        unloaded_keys: &[(i32, i32)],
        camera_pos: Vec3,
    ) -> Vec<((i32, i32), u32)> {
        upload_chunks_into(
            &self.device,
            &self.queue,
            &mut self.portal_chunk_buffers,
            mesh_cache,
            unloaded_keys,
            camera_pos,
        )
    }

    pub(super) fn upload_portal_entity_tris(&mut self, portal_entity_tris: &[Vec<Triangle>; 2]) {
        for (p_idx, tris) in portal_entity_tris.iter().enumerate() {
            if tris.is_empty() {
                self.portal_entity_buffers[p_idx].2 = 0;
                continue;
            }
            let mut verts = Vec::with_capacity(tris.len() * 3);
            for tri in tris {
                let layer = VulkanContext::texture_layer(tri.texture);
                verts.push(pack_gpu_vertex(&tri.v0, layer));
                verts.push(pack_gpu_vertex(&tri.v1, layer));
                verts.push(pack_gpu_vertex(&tri.v2, layer));
            }
            let bytes: &[u8] = bytemuck::cast_slice(&verts);
            if bytes.len() > self.portal_entity_buffers[p_idx].1 {
                let new_cap = bytes.len().next_power_of_two().max(4096);
                let label = if p_idx == 0 {
                    "RustCraft portal 0 entity buffer"
                } else {
                    "RustCraft portal 1 entity buffer"
                };
                self.portal_entity_buffers[p_idx].0 =
                    self.device.create_buffer(&::wgpu::BufferDescriptor {
                        label: Some(label),
                        size: new_cap as u64,
                        usage: ::wgpu::BufferUsages::VERTEX | ::wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                self.portal_entity_buffers[p_idx].1 = new_cap;
            }
            self.queue
                .write_buffer(&self.portal_entity_buffers[p_idx].0, 0, bytes);
            self.portal_entity_buffers[p_idx].2 = verts.len() as u32;
        }
    }
}

pub(super) fn upload_chunks_into(
    device: &::wgpu::Device,
    queue: &::wgpu::Queue,
    target_buffers: &mut HashMap<(i32, i32), GpuChunk>,
    mesh_cache: &mut HashMap<(i32, i32), Vec<Triangle>>,
    unloaded_keys: &[(i32, i32)],
    camera_pos: Vec3,
) -> Vec<((i32, i32), u32)> {
    for key in unloaded_keys {
        target_buffers.remove(key);
    }

    if mesh_cache.is_empty() {
        return Vec::new();
    }

    let mut chunks_to_update: Vec<(i32, i32)> = mesh_cache.keys().copied().collect();

    // DLACZEGO: Uploading dozens or hundreds of fresh chunks in one frame stalls GPU command
    // submission and causes severe frame spikes at high render distances; pick nearest chunks
    // within a per-frame budget.
    #[cfg(target_os = "android")]
    const MAX_CHUNK_UPLOADS_PER_FRAME: usize = 4;
    #[cfg(not(target_os = "android"))]
    const MAX_CHUNK_UPLOADS_PER_FRAME: usize = 16;

    if chunks_to_update.len() > MAX_CHUNK_UPLOADS_PER_FRAME {
        let cam_cx = (camera_pos.x / 16.0).floor() as i32;
        let cam_cz = (camera_pos.z / 16.0).floor() as i32;
        chunks_to_update.select_nth_unstable_by_key(MAX_CHUNK_UPLOADS_PER_FRAME, |&(cx, cz)| {
            let dx = (cx - cam_cx) as i64;
            let dz = (cz - cam_cz) as i64;
            dx * dx + dz * dz
        });
        chunks_to_update.truncate(MAX_CHUNK_UPLOADS_PER_FRAME);
    }

    // DLACZEGO: Drain staged CPU Vec<Triangle> meshes on upload so WGPU does not retain >2 GB
    // of redundant CPU geometry alongside VRAM vertex buffers at high render distances.
    let batch: Vec<((i32, i32), Vec<Triangle>)> = chunks_to_update
        .into_iter()
        .filter_map(|key| mesh_cache.remove(&key).map(|tris| (key, tris)))
        .collect();

    let updated_buffers: Vec<PackedChunk> = batch
        .into_par_iter()
        .map(|(key, triangles)| {
            let tri_count = triangles.len() as u32;
            let mut opaque = Vec::with_capacity(triangles.len() * 3);
            let mut cutout = Vec::new();
            let mut trans = Vec::new();

            for triangle in &triangles {
                let layer = VulkanContext::texture_layer(triangle.texture);
                let dest = match triangle.texture.render_pass() {
                    TextureRenderPass::Transparent => &mut trans,
                    TextureRenderPass::Cutout => &mut cutout,
                    TextureRenderPass::Opaque => &mut opaque,
                };

                dest.push(pack_gpu_vertex(&triangle.v0, layer));
                dest.push(pack_gpu_vertex(&triangle.v1, layer));
                dest.push(pack_gpu_vertex(&triangle.v2, layer));
            }
            PackedChunk {
                key,
                tri_count,
                opaque,
                cutout,
                trans,
            }
        })
        .collect();

    let mut uploaded_counts = Vec::with_capacity(updated_buffers.len());
    for packed in updated_buffers {
        let key = packed.key;
        uploaded_counts.push((key, packed.tri_count));

        let update_or_create = |existing: Option<(::wgpu::Buffer, usize)>,
                                verts: &[GpuVertex],
                                label: &'static str|
         -> (Option<::wgpu::Buffer>, usize) {
            if verts.is_empty() {
                // DLACZEGO: Avoid allocating 4KB+ dummy GPU buffers for empty cutout/transparent
                // passes across thousands of chunks.
                return (None, 0);
            }
            let bytes: &[u8] = bytemuck::cast_slice(verts);
            if let Some((buf, cap)) = existing {
                if bytes.len() <= cap {
                    queue.write_buffer(&buf, 0, bytes);
                    return (Some(buf), cap);
                }
            }
            let new_cap = bytes.len().max(1024);
            let buf = device.create_buffer(&::wgpu::BufferDescriptor {
                label: Some(label),
                size: new_cap as u64,
                usage: ::wgpu::BufferUsages::VERTEX | ::wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buf, 0, bytes);
            (Some(buf), new_cap)
        };

        let (existing_opaque, existing_cutout, existing_trans) = match target_buffers.remove(&key) {
            Some(c) => (
                c.opaque.map(|b| (b, c.opaque_capacity)),
                c.cutout.map(|b| (b, c.cutout_capacity)),
                c.transparent.map(|b| (b, c.transparent_capacity)),
            ),
            None => (None, None, None),
        };

        let (opaque_buf, opaque_cap) = update_or_create(
            existing_opaque,
            &packed.opaque,
            "RustCraft opaque chunk buffer",
        );
        let (cutout_buf, cutout_cap) = update_or_create(
            existing_cutout,
            &packed.cutout,
            "RustCraft cutout chunk buffer",
        );
        let (trans_buf, trans_cap) = update_or_create(
            existing_trans,
            &packed.trans,
            "RustCraft transparent chunk buffer",
        );

        target_buffers.insert(
            key,
            GpuChunk {
                opaque: opaque_buf,
                opaque_capacity: opaque_cap,
                opaque_count: packed.opaque.len() as u32,
                cutout: cutout_buf,
                cutout_capacity: cutout_cap,
                cutout_count: packed.cutout.len() as u32,
                transparent: trans_buf,
                transparent_capacity: trans_cap,
                transparent_count: packed.trans.len() as u32,
            },
        );
    }

    uploaded_counts
}
