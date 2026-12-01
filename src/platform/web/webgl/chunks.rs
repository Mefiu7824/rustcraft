//! WebGL2 terrain vertex packing, VAO/VBO chunk pool, and synchronous WASM mesh upload.

use bytemuck::{Pod, Zeroable};

use crate::features::meshing::Vertex;
use crate::features::rendering::atlas::TextureId;

#[cfg(target_arch = "wasm32")]
use std::collections::{HashMap, HashSet};
#[cfg(target_arch = "wasm32")]
use web_sys::{WebGl2RenderingContext as GL, WebGlBuffer, WebGlVertexArrayObject};

#[cfg(target_arch = "wasm32")]
use crate::core::math::{Mat4, Vec3};
#[cfg(target_arch = "wasm32")]
use crate::features::meshing::{build_chunk_mesh_from_job, ChunkMeshJob, Triangle};
#[cfg(target_arch = "wasm32")]
use crate::features::rendering::atlas::TextureRenderPass;
#[cfg(target_arch = "wasm32")]
use crate::features::rendering::chunk_spawn_y_offset;
#[cfg(target_arch = "wasm32")]
use crate::features::rendering::software::Renderer;
#[cfg(target_arch = "wasm32")]
use crate::features::world::{DimensionId, PortalRenderView, World};

/// 24-byte GPU vertex matching `TERRAIN_VERT` attribute locations `0..=3`.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct WebGlTerrainVertex {
    pub position: [f32; 3],
    pub uv: [u8; 2],
    pub _pad: [u8; 2],
    pub light: [u8; 4],
    pub texture_layer: u32,
}

#[inline]
pub fn pack_terrain_vertex(v: &Vertex, texture: TextureId) -> WebGlTerrainVertex {
    WebGlTerrainVertex {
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
        texture_layer: texture.layer(),
    }
}

#[cfg(target_arch = "wasm32")]
struct ChunkPassBuffer {
    vao: WebGlVertexArrayObject,
    vbo: WebGlBuffer,
    count: i32,
    capacity_bytes: usize,
}

#[cfg(target_arch = "wasm32")]
impl ChunkPassBuffer {
    fn new(gl: &GL) -> Result<Self, String> {
        let vao = gl
            .create_vertex_array()
            .ok_or_else(|| "Failed to create terrain chunk VAO".to_owned())?;
        let vbo = gl
            .create_buffer()
            .ok_or_else(|| "Failed to create terrain chunk VBO".to_owned())?;

        gl.bind_vertex_array(Some(&vao));
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&vbo));
        let stride = std::mem::size_of::<WebGlTerrainVertex>() as i32;
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_with_i32(0, 3, GL::FLOAT, false, stride, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_with_i32(1, 2, GL::UNSIGNED_BYTE, true, stride, 12);
        gl.enable_vertex_attrib_array(2);
        gl.vertex_attrib_pointer_with_i32(2, 4, GL::UNSIGNED_BYTE, true, stride, 16);
        gl.enable_vertex_attrib_array(3);
        gl.vertex_attrib_i_pointer_with_i32(3, 1, GL::UNSIGNED_INT, stride, 20);
        gl.bind_vertex_array(None);

        Ok(Self {
            vao,
            vbo,
            count: 0,
            capacity_bytes: 0,
        })
    }

    fn upload(&mut self, gl: &GL, verts: &[WebGlTerrainVertex]) {
        self.count = verts.len() as i32;
        if verts.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(verts);
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&self.vbo));
        if bytes.len() <= self.capacity_bytes {
            gl.buffer_sub_data_with_i32_and_u8_array(GL::ARRAY_BUFFER, 0, bytes);
        } else {
            let new_cap = bytes.len().max(4096);
            let mut padded = vec![0u8; new_cap];
            padded[..bytes.len()].copy_from_slice(bytes);
            gl.buffer_data_with_u8_array(GL::ARRAY_BUFFER, &padded, GL::DYNAMIC_DRAW);
            self.capacity_bytes = new_cap;
        }
    }

    fn destroy(self, gl: &GL) {
        gl.delete_buffer(Some(&self.vbo));
        gl.delete_vertex_array(Some(&self.vao));
    }
}

#[cfg(target_arch = "wasm32")]
pub struct WebGlChunkGpu {
    opaque: ChunkPassBuffer,
    cutout: ChunkPassBuffer,
    transparent: ChunkPassBuffer,
    pub total_tris: u32,
}

#[cfg(target_arch = "wasm32")]
impl WebGlChunkGpu {
    fn new(gl: &GL) -> Result<Self, String> {
        Ok(Self {
            opaque: ChunkPassBuffer::new(gl)?,
            cutout: ChunkPassBuffer::new(gl)?,
            transparent: ChunkPassBuffer::new(gl)?,
            total_tris: 0,
        })
    }

    fn upload(
        &mut self,
        gl: &GL,
        opaque: &[WebGlTerrainVertex],
        cutout: &[WebGlTerrainVertex],
        trans: &[WebGlTerrainVertex],
    ) {
        self.opaque.upload(gl, opaque);
        self.cutout.upload(gl, cutout);
        self.transparent.upload(gl, trans);
        self.total_tris = ((opaque.len() + cutout.len() + trans.len()) / 3) as u32;
    }

    pub fn draw_pass(&self, gl: &GL, pass: u8) {
        let buf = match pass {
            0 => &self.opaque,
            1 => &self.cutout,
            _ => &self.transparent,
        };
        if buf.count <= 0 {
            return;
        }
        gl.bind_vertex_array(Some(&buf.vao));
        gl.draw_arrays(GL::TRIANGLES, 0, buf.count);
    }

    fn destroy(self, gl: &GL) {
        self.opaque.destroy(gl);
        self.cutout.destroy(gl);
        self.transparent.destroy(gl);
    }
}

#[cfg(target_arch = "wasm32")]
pub struct WebGlChunkPool {
    pub active: HashMap<(i32, i32), WebGlChunkGpu>,
    pub portal: HashMap<(i32, i32), WebGlChunkGpu>,
    pub active_spawn_times: HashMap<(i32, i32), f32>,
    pub portal_spawn_times: HashMap<(i32, i32), f32>,
    dirty_queue: HashSet<(i32, i32)>,
    portal_dirty_queue: HashSet<(i32, i32)>,
    active_dimension: DimensionId,
}

#[cfg(target_arch = "wasm32")]
impl WebGlChunkPool {
    pub fn new() -> Self {
        Self {
            active: HashMap::with_capacity(256),
            portal: HashMap::with_capacity(64),
            active_spawn_times: HashMap::with_capacity(256),
            portal_spawn_times: HashMap::with_capacity(64),
            dirty_queue: HashSet::with_capacity(128),
            portal_dirty_queue: HashSet::with_capacity(64),
            active_dimension: DimensionId::Overworld,
        }
    }

    pub fn clear(&mut self, gl: &GL) {
        for (_, c) in self.active.drain() {
            c.destroy(gl);
        }
        for (_, c) in self.portal.drain() {
            c.destroy(gl);
        }
        self.active_spawn_times.clear();
        self.portal_spawn_times.clear();
        self.dirty_queue.clear();
        self.portal_dirty_queue.clear();
    }

    pub fn sync_world_chunks(
        &mut self,
        gl: &GL,
        world: &mut World,
        cam_pos: Vec3,
        view_proj: &Mat4,
        total_time: f32,
        is_occluded: bool,
    ) -> (Vec<(i32, i32)>, u32, u32) {
        if world.active_dimension != self.active_dimension {
            std::mem::swap(&mut self.active, &mut self.portal);
            std::mem::swap(&mut self.active_spawn_times, &mut self.portal_spawn_times);
            std::mem::swap(&mut self.dirty_queue, &mut self.portal_dirty_queue);
            self.active_dimension = world.active_dimension;
        }

        let evicted: Vec<(i32, i32)> = self
            .active
            .keys()
            .copied()
            .filter(|k| !world.chunks.contains_key(k))
            .collect();
        for k in evicted {
            if let Some(gpu) = self.active.remove(&k) {
                gpu.destroy(gl);
            }
            self.active_spawn_times.remove(&k);
            self.dirty_queue.remove(&k);
        }

        for (&key, chunk) in &mut world.chunks {
            self.active_spawn_times.entry(key).or_insert(total_time);
            if chunk.dirty || !self.active.contains_key(&key) {
                chunk.dirty = false;
                self.dirty_queue.insert(key);
            }
        }

        let budget = if self.active.len() < 9 { 4 } else { 2 };
        let mut candidates: Vec<(i32, i32)> = self.dirty_queue.iter().copied().collect();
        candidates.sort_by(|&(ax, az), &(bx, bz)| {
            let da = chunk_dist_sq(ax, az, cam_pos.x, cam_pos.z);
            let db = chunk_dist_sq(bx, bz, cam_pos.x, cam_pos.z);
            da.total_cmp(&db)
        });

        for key in candidates.into_iter().take(budget) {
            self.dirty_queue.remove(&key);
            if let Some(job) = world.create_mesh_job(key) {
                upload_job(gl, &mut self.active, &job);
            }
        }

        let mut visible = Vec::with_capacity(self.active.len());
        if is_occluded {
            let (cx, cz, _, _) = World::world_to_chunk(cam_pos.x.floor() as i32, cam_pos.z.floor() as i32);
            if self.active.contains_key(&(cx, cz)) {
                visible.push((cx, cz));
            }
        } else {
            for &key in self.active.keys() {
                if Renderer::chunk_visible(key, view_proj) {
                    visible.push(key);
                }
            }
        }
        visible.sort_by(|&(ax, az), &(bx, bz)| {
            chunk_dist_sq(ax, az, cam_pos.x, cam_pos.z)
                .total_cmp(&chunk_dist_sq(bx, bz, cam_pos.x, cam_pos.z))
        });

        let total_tris: u32 = self.active.values().map(|c| c.total_tris).sum();
        let visible_tris: u32 = visible
            .iter()
            .filter_map(|k| self.active.get(k))
            .map(|c| c.total_tris)
            .sum();

        (visible, visible_tris, total_tris.saturating_sub(visible_tris))
    }

    pub fn sync_portal_chunks(
        &mut self,
        gl: &GL,
        world: &mut World,
        portal_views: &[PortalRenderView],
        total_time: f32,
    ) -> Vec<(i32, i32)> {
        let evicted: Vec<(i32, i32)> = self
            .portal
            .keys()
            .copied()
            .filter(|k| !world.other_dim.chunks.contains_key(k))
            .collect();
        for k in evicted {
            if let Some(gpu) = self.portal.remove(&k) {
                gpu.destroy(gl);
            }
            self.portal_spawn_times.remove(&k);
            self.portal_dirty_queue.remove(&k);
        }

        for (&key, chunk) in &mut world.other_dim.chunks {
            self.portal_spawn_times.entry(key).or_insert(total_time);
            if chunk.dirty || !self.portal.contains_key(&key) {
                chunk.dirty = false;
                self.portal_dirty_queue.insert(key);
            }
        }

        let pending: Vec<(i32, i32)> = self.portal_dirty_queue.iter().copied().take(3).collect();
        for key in pending {
            self.portal_dirty_queue.remove(&key);
            if let Some(job) = world.create_other_dim_mesh_job(key) {
                upload_job(gl, &mut self.portal, &job);
            }
        }

        let mut visible = Vec::with_capacity(self.portal.len());
        for &key in self.portal.keys() {
            let vis = portal_views.iter().any(|pv| {
                let m = &pv.virtual_view_proj;
                let vp = Mat4 {
                    m: [
                        m[0][0], m[0][1], m[0][2], m[0][3], m[1][0], m[1][1], m[1][2], m[1][3],
                        m[2][0], m[2][1], m[2][2], m[2][3], m[3][0], m[3][1], m[3][2], m[3][3],
                    ],
                };
                Renderer::chunk_visible(key, &vp)
            });
            if vis {
                visible.push(key);
            }
        }
        visible
    }

    pub fn spawn_y_offset(&self, portal_dim: bool, chunk_anim: bool, total_time: f32, key: &(i32, i32)) -> f32 {
        let map = if portal_dim {
            &self.portal_spawn_times
        } else {
            &self.active_spawn_times
        };
        let spawn = map.get(key).copied().unwrap_or(total_time);
        chunk_spawn_y_offset(chunk_anim, total_time, spawn)
    }
}

#[cfg(target_arch = "wasm32")]
#[inline]
pub fn chunk_dist_sq(cx: i32, cz: i32, cam_x: f32, cam_z: f32) -> f32 {
    let dx = (cx as f32 * 16.0 + 8.0) - cam_x;
    let dz = (cz as f32 * 16.0 + 8.0) - cam_z;
    dx * dx + dz * dz
}

#[cfg(target_arch = "wasm32")]
fn upload_job(gl: &GL, target: &mut HashMap<(i32, i32), WebGlChunkGpu>, job: &ChunkMeshJob) {
    let tris: Vec<Triangle> = build_chunk_mesh_from_job(job);
    let mut opaque = Vec::with_capacity(tris.len() * 3);
    let mut cutout = Vec::with_capacity(tris.len() / 4 * 3);
    let mut trans = Vec::with_capacity(tris.len() / 4 * 3);

    for t in &tris {
        let dst = match t.texture.render_pass() {
            TextureRenderPass::Transparent => &mut trans,
            TextureRenderPass::Cutout => &mut cutout,
            TextureRenderPass::Opaque => &mut opaque,
        };
        dst.push(pack_terrain_vertex(&t.v0, t.texture));
        dst.push(pack_terrain_vertex(&t.v1, t.texture));
        dst.push(pack_terrain_vertex(&t.v2, t.texture));
    }

    if let Some(existing) = target.get_mut(&job.key) {
        existing.upload(gl, &opaque, &cutout, &trans);
    } else if let Ok(mut created) = WebGlChunkGpu::new(gl) {
        created.upload(gl, &opaque, &cutout, &trans);
        target.insert(job.key, created);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::math::Vec3;

    #[test]
    fn packs_terrain_vertex_with_24_byte_layout() {
        assert_eq!(std::mem::size_of::<WebGlTerrainVertex>(), 24);
        let v = Vertex::lit(Vec3::new(1.5, 64.0, -3.25), (0.5, 1.0), 0.8, 1.0, 0.2);
        let packed = pack_terrain_vertex(&v, TextureId::GrassTop);
        assert_eq!(packed.position, [1.5, 64.0, -3.25]);
        assert_eq!(packed.uv, [127, 255]);
        assert_eq!(packed.light, [204, 255, 51, 0]);
        assert_eq!(packed.texture_layer, TextureId::GrassTop.layer());
    }
}
