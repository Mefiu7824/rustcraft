//! WebGL2 transient 3D entity/cloud/weather/hand quad batcher implementing `EntityQuadSink`.

use bytemuck::{Pod, Zeroable};

use crate::core::math::Vec3;
use crate::features::rendering::gpu_batch::EntityQuadSink;
use crate::graphics::atlas::TextureId;

#[cfg(target_arch = "wasm32")]
use web_sys::{WebGl2RenderingContext as GL, WebGlBuffer, WebGlVertexArrayObject};

/// 32-byte transient vertex matching `ENTITY_VERT` attribute locations `0..=4`.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct WebGlEntityVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub texture_layer: u32,
    pub color: [u8; 4],
    pub tint: [u8; 4],
}

const NO_TEXTURE_LAYER: u32 = u32::MAX;

#[inline]
fn color_to_u8(c: [f32; 4]) -> [u8; 4] {
    [
        (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[derive(Default)]
pub struct WebGlEntityBatch {
    pub verts: Vec<WebGlEntityVertex>,
    pub indices: Vec<u32>,
}

impl WebGlEntityBatch {
    pub fn clear(&mut self) {
        self.verts.clear();
        self.indices.clear();
    }

    #[inline(always)]
    fn push_quad_raw(
        &mut self,
        c0: Vec3,
        c1: Vec3,
        c2: Vec3,
        c3: Vec3,
        uvs: [(f32, f32); 4],
        texture_layer: u32,
        color: [f32; 4],
        tint: [u8; 4],
    ) {
        let base = self.verts.len() as u32;
        let rgba = color_to_u8(color);
        self.verts.push(WebGlEntityVertex {
            pos: [c0.x, c0.y, c0.z],
            uv: [uvs[0].0, uvs[0].1],
            texture_layer,
            color: rgba,
            tint,
        });
        self.verts.push(WebGlEntityVertex {
            pos: [c1.x, c1.y, c1.z],
            uv: [uvs[1].0, uvs[1].1],
            texture_layer,
            color: rgba,
            tint,
        });
        self.verts.push(WebGlEntityVertex {
            pos: [c2.x, c2.y, c2.z],
            uv: [uvs[2].0, uvs[2].1],
            texture_layer,
            color: rgba,
            tint,
        });
        self.verts.push(WebGlEntityVertex {
            pos: [c3.x, c3.y, c3.z],
            uv: [uvs[3].0, uvs[3].1],
            texture_layer,
            color: rgba,
            tint,
        });
        self.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

impl EntityQuadSink for WebGlEntityBatch {
    #[inline(always)]
    fn push_textured_quad(
        &mut self,
        c0: Vec3,
        c1: Vec3,
        c2: Vec3,
        c3: Vec3,
        tex: TextureId,
        color: [f32; 4],
        tint: [u8; 4],
    ) {
        let layer = tex.layer();
        self.push_quad_raw(
            c0,
            c1,
            c2,
            c3,
            [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)],
            layer,
            color,
            tint,
        );
    }

    #[inline(always)]
    fn push_untextured_quad(
        &mut self,
        c0: Vec3,
        c1: Vec3,
        c2: Vec3,
        c3: Vec3,
        color: [f32; 4],
    ) {
        self.push_quad_raw(
            c0,
            c1,
            c2,
            c3,
            [(0.0, 0.0); 4],
            NO_TEXTURE_LAYER,
            color,
            [0; 4],
        );
    }
}

#[cfg(target_arch = "wasm32")]
pub struct WebGlEntityDrawer {
    vao: WebGlVertexArrayObject,
    vbo: WebGlBuffer,
    ebo: WebGlBuffer,
    vbo_cap_bytes: usize,
    ebo_cap_bytes: usize,
}

#[cfg(target_arch = "wasm32")]
impl WebGlEntityDrawer {
    pub fn new(gl: &GL) -> Result<Self, String> {
        let vao = gl
            .create_vertex_array()
            .ok_or_else(|| "Failed to create entity VAO".to_owned())?;
        let vbo = gl
            .create_buffer()
            .ok_or_else(|| "Failed to create entity VBO".to_owned())?;
        let ebo = gl
            .create_buffer()
            .ok_or_else(|| "Failed to create entity EBO".to_owned())?;

        gl.bind_vertex_array(Some(&vao));
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&vbo));
        let stride = std::mem::size_of::<WebGlEntityVertex>() as i32;
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_with_i32(0, 3, GL::FLOAT, false, stride, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_with_i32(1, 2, GL::FLOAT, false, stride, 12);
        gl.enable_vertex_attrib_array(2);
        gl.vertex_attrib_i_pointer_with_i32(2, 1, GL::UNSIGNED_INT, stride, 20);
        gl.enable_vertex_attrib_array(3);
        gl.vertex_attrib_pointer_with_i32(3, 4, GL::UNSIGNED_BYTE, true, stride, 24);
        gl.enable_vertex_attrib_array(4);
        gl.vertex_attrib_pointer_with_i32(4, 4, GL::UNSIGNED_BYTE, true, stride, 28);
        gl.bind_buffer(GL::ELEMENT_ARRAY_BUFFER, Some(&ebo));
        gl.bind_vertex_array(None);

        Ok(Self {
            vao,
            vbo,
            ebo,
            vbo_cap_bytes: 0,
            ebo_cap_bytes: 0,
        })
    }

    pub fn upload(&mut self, gl: &GL, batch: &WebGlEntityBatch) {
        if batch.indices.is_empty() {
            return;
        }
        let vbytes: &[u8] = bytemuck::cast_slice(&batch.verts);
        let ibytes: &[u8] = bytemuck::cast_slice(&batch.indices);

        gl.bind_vertex_array(Some(&self.vao));
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&self.vbo));
        if vbytes.len() <= self.vbo_cap_bytes {
            gl.buffer_sub_data_with_i32_and_u8_array(GL::ARRAY_BUFFER, 0, vbytes);
        } else {
            let cap = vbytes.len().next_power_of_two().max(8192);
            let mut pad = vec![0u8; cap];
            pad[..vbytes.len()].copy_from_slice(vbytes);
            gl.buffer_data_with_u8_array(GL::ARRAY_BUFFER, &pad, GL::DYNAMIC_DRAW);
            self.vbo_cap_bytes = cap;
        }

        gl.bind_buffer(GL::ELEMENT_ARRAY_BUFFER, Some(&self.ebo));
        if ibytes.len() <= self.ebo_cap_bytes {
            gl.buffer_sub_data_with_i32_and_u8_array(GL::ELEMENT_ARRAY_BUFFER, 0, ibytes);
        } else {
            let cap = ibytes.len().next_power_of_two().max(4096);
            let mut pad = vec![0u8; cap];
            pad[..ibytes.len()].copy_from_slice(ibytes);
            gl.buffer_data_with_u8_array(GL::ELEMENT_ARRAY_BUFFER, &pad, GL::DYNAMIC_DRAW);
            self.ebo_cap_bytes = cap;
        }
        gl.bind_vertex_array(None);
    }

    pub fn draw_range(&self, gl: &GL, start_idx: usize, end_idx: usize) -> u32 {
        let count = end_idx.saturating_sub(start_idx);
        if count == 0 {
            return 0;
        }
        gl.bind_vertex_array(Some(&self.vao));
        let byte_offset = (start_idx * std::mem::size_of::<u32>()) as i32;
        gl.draw_elements_with_i32(GL::TRIANGLES, count as i32, GL::UNSIGNED_INT, byte_offset);
        (count / 3) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_textured_and_untextured_entity_quads() {
        assert_eq!(std::mem::size_of::<WebGlEntityVertex>(), 32);
        let mut batch = WebGlEntityBatch::default();
        batch.push_textured_quad(
            Vec3::zero(),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            TextureId::Stone,
            [1.0, 0.5, 0.25, 1.0],
            [255, 0, 0, 128],
        );
        batch.push_untextured_quad(
            Vec3::zero(),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            [0.8, 0.8, 0.8, 0.5],
        );
        assert_eq!(batch.verts.len(), 8);
        assert_eq!(batch.indices.len(), 12);
        assert_eq!(batch.verts[0].texture_layer, TextureId::Stone.layer());
        assert!(batch.verts[..4]
            .iter()
            .all(|vertex| vertex.texture_layer == TextureId::Stone.layer()));
        assert_eq!(batch.verts[4].texture_layer, NO_TEXTURE_LAYER);
        assert_eq!(batch.verts[0].tint, [255, 0, 0, 128]);
        assert_eq!(std::mem::offset_of!(WebGlEntityVertex, texture_layer), 20);
        assert_eq!(std::mem::offset_of!(WebGlEntityVertex, color), 24);
        assert_eq!(std::mem::offset_of!(WebGlEntityVertex, tint), 28);
    }
}
