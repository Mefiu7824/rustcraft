//! Non-allocating transient GXM entity vertex/index writer backed by CDRAM pools.
//! Implements `EntityQuadSink` so shared `features::rendering::gpu_batch` emitters target Vita CDRAM directly.

#![allow(dead_code)]

use crate::core::math::Vec3;
use crate::features::rendering::gpu_batch::EntityQuadSink;
use crate::graphics::atlas::TextureId;

use super::textures::atlas_uv;
use super::types::GxmEntityVertex;

/// Non-allocating transient vertex/index writer backed by the active CDRAM entity buffer slice.
pub(super) struct EntityBatch {
    pub(super) vb: *mut GxmEntityVertex,
    pub(super) ib: *mut u16,
    pub(super) v_count: usize,
    pub(super) i_count: usize,
    pub(super) max_verts: usize,
    pub(super) max_idx: usize,
}

impl EntityBatch {
    #[inline]
    pub(super) fn new(
        vb: *mut GxmEntityVertex,
        ib: *mut u16,
        max_verts: usize,
        max_idx: usize,
    ) -> Self {
        Self { vb, ib, v_count: 0, i_count: 0, max_verts, max_idx }
    }

    #[inline]
    pub(super) fn with_cursor(
        vb: *mut GxmEntityVertex,
        ib: *mut u16,
        v_count: usize,
        i_count: usize,
        max_verts: usize,
        max_idx: usize,
    ) -> Self {
        Self { vb, ib, v_count, i_count, max_verts, max_idx }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(super) fn push_quad_raw(
        &mut self,
        c0: Vec3,
        c1: Vec3,
        c2: Vec3,
        c3: Vec3,
        uvs: [(f32, f32); 4],
        color: [f32; 4],
        tint: [u8; 4],
    ) {
        if self.v_count + 4 > self.max_verts || self.i_count + 6 > self.max_idx {
            return;
        }
        let base = self.v_count as u16;
        unsafe {
            *self.vb.add(self.v_count) = GxmEntityVertex { x: c0.x, y: c0.y, z: c0.z, u: uvs[0].0, v: uvs[0].1, color, tint };
            *self.vb.add(self.v_count + 1) = GxmEntityVertex { x: c1.x, y: c1.y, z: c1.z, u: uvs[1].0, v: uvs[1].1, color, tint };
            *self.vb.add(self.v_count + 2) = GxmEntityVertex { x: c2.x, y: c2.y, z: c2.z, u: uvs[2].0, v: uvs[2].1, color, tint };
            *self.vb.add(self.v_count + 3) = GxmEntityVertex { x: c3.x, y: c3.y, z: c3.z, u: uvs[3].0, v: uvs[3].1, color, tint };

            *self.ib.add(self.i_count) = base;
            *self.ib.add(self.i_count + 1) = base + 1;
            *self.ib.add(self.i_count + 2) = base + 2;
            *self.ib.add(self.i_count + 3) = base;
            *self.ib.add(self.i_count + 4) = base + 2;
            *self.ib.add(self.i_count + 5) = base + 3;
        }
        self.v_count += 4;
        self.i_count += 6;
    }
}

impl EntityQuadSink for EntityBatch {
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
        let (u0, v0, u1, v1) = atlas_uv(tex);
        self.push_quad_raw(c0, c1, c2, c3, [(u0, v1), (u1, v1), (u1, v0), (u0, v0)], color, tint);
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
        // DLACZEGO: u < 0.0 signals entity.frag.cg to skip texture lookup and use flat vertex color.
        self.push_quad_raw(c0, c1, c2, c3, [(-1.0, 0.0); 4], color, [0, 0, 0, 0]);
    }
}
