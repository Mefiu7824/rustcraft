//! Backend-independent 3D hinged chest lid and iron latch geometry emitter.
//! Shared between software, WGPU readback, and PS Vita `libgxm` renderers with zero platform `#[cfg]`.

use crate::core::math::{IVec3, Vec3};
use crate::features::rendering::atlas::TextureId;

#[derive(Copy, Clone, Debug)]
pub struct ChestBox {
    pub origin: Vec3,
    pub center: Vec3,
    pub size: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub tex_top: TextureId,
    pub tex_bottom: TextureId,
    pub tex_front: TextureId,
    pub tex_back: TextureId,
    pub tex_left: TextureId,
    pub tex_right: TextureId,
}

impl ChestBox {
    #[inline]
    pub fn world_corners(&self) -> [Vec3; 8] {
        let half = Vec3::new(self.size.x * 0.5, self.size.y * 0.5, self.size.z * 0.5);
        let get_pt = |sx: f32, sy: f32, sz: f32| -> Vec3 {
            self.origin
                + self.right * (self.center.x + sx * half.x)
                + self.up * (self.center.y + sy * half.y)
                + self.forward * (self.center.z + sz * half.z)
        };
        [
            get_pt(-1.0, -1.0, -1.0),
            get_pt(1.0, -1.0, -1.0),
            get_pt(1.0, 1.0, -1.0),
            get_pt(-1.0, 1.0, -1.0),
            get_pt(-1.0, -1.0, 1.0),
            get_pt(1.0, -1.0, 1.0),
            get_pt(1.0, 1.0, 1.0),
            get_pt(-1.0, 1.0, 1.0),
        ]
    }

    /// Emits backface-culled CCW quads `(p0, p1, p2, p3, tex, shade)` matching block winding.
    #[inline]
    pub fn emit_visible_faces<F>(&self, camera_pos: Vec3, mut on_face: F)
    where
        F: FnMut(Vec3, Vec3, Vec3, Vec3, TextureId, f32),
    {
        let pts = self.world_corners();
        let mut emit = |i0: usize, i1: usize, i2: usize, i3: usize, tex: TextureId, shade: f32| {
            let (p0, p1, p2, p3) = (pts[i0], pts[i1], pts[i2], pts[i3]);
            let normal = (p1 - p0).cross(p3 - p0);
            let center = (p0 + p1 + p2 + p3) * 0.25;
            if (center - camera_pos).dot(normal) < 0.0 {
                on_face(p0, p1, p2, p3, tex, shade);
            }
        };

        emit(4, 5, 6, 7, self.tex_front, 0.85);
        emit(1, 0, 3, 2, self.tex_back, 0.85);
        emit(5, 1, 2, 6, self.tex_right, 0.70);
        emit(0, 4, 7, 3, self.tex_left, 0.70);
        emit(7, 6, 2, 3, self.tex_top, 1.00);
        emit(0, 1, 5, 4, self.tex_bottom, 0.50);
    }
}

/// Emits the hinged chest lid and protruding 3D iron latch rotated by `lid_angle` radians.
pub fn emit_chest_lid_boxes<F>(pos: IVec3, facing_yaw: f32, lid_angle: f32, mut emit: F)
where
    F: FnMut(ChestBox),
{
    let fwd = Vec3::new(facing_yaw.sin(), 0.0, facing_yaw.cos());
    let right = Vec3::new(facing_yaw.cos(), 0.0, -facing_yaw.sin());
    let world_up = Vec3::new(0.0, 1.0, 0.0);

    let hinge = Vec3::new(pos.x as f32 + 0.5, pos.y as f32 + 0.625, pos.z as f32 + 0.5)
        - fwd * 0.4375;
    let (sa, ca) = lid_angle.sin_cos();
    let lid_fwd = fwd * ca + world_up * sa;
    let lid_up = world_up * ca - fwd * sa;

    emit(ChestBox {
        origin: hinge,
        center: Vec3::new(0.0, 0.125, 0.4375),
        size: Vec3::new(0.875, 0.25, 0.875),
        forward: lid_fwd,
        right,
        up: lid_up,
        tex_top: TextureId::ChestTop,
        tex_bottom: TextureId::ChestTop,
        tex_front: TextureId::ChestFront,
        tex_back: TextureId::ChestSide,
        tex_left: TextureId::ChestSide,
        tex_right: TextureId::ChestSide,
    });

    emit(ChestBox {
        origin: hinge,
        center: Vec3::new(0.0, 0.0, 0.90625),
        size: Vec3::new(0.125, 0.25, 0.0625),
        forward: lid_fwd,
        right,
        up: lid_up,
        tex_top: TextureId::IronBlock,
        tex_bottom: TextureId::IronBlock,
        tex_front: TextureId::IronBlock,
        tex_back: TextureId::IronBlock,
        tex_left: TextureId::IronBlock,
        tex_right: TextureId::IronBlock,
    });
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    #[test]
    fn chest_lid_and_latch_transform_from_closed_to_open() {
        let mut closed_boxes = Vec::new();
        emit_chest_lid_boxes(IVec3::new(2, 10, 4), 0.0, 0.0, |b| closed_boxes.push(b));
        assert_eq!(closed_boxes.len(), 2);

        let closed_lid = closed_boxes[0].world_corners();
        let min_y = closed_lid.iter().map(|c| c.y).fold(f32::MAX, f32::min);
        let max_y = closed_lid.iter().map(|c| c.y).fold(f32::MIN, f32::max);
        assert!((min_y - 10.625).abs() < 1e-4);
        assert!((max_y - 10.875).abs() < 1e-4);

        let mut open_boxes = Vec::new();
        emit_chest_lid_boxes(IVec3::new(2, 10, 4), 0.0, FRAC_PI_2, |b| open_boxes.push(b));
        let open_lid = open_boxes[0].world_corners();
        let open_min_y = open_lid.iter().map(|c| c.y).fold(f32::MAX, f32::min);
        let open_max_y = open_lid.iter().map(|c| c.y).fold(f32::MIN, f32::max);
        assert!(open_min_y >= 10.625 - 1e-4);
        assert!((open_max_y - 11.5).abs() < 1e-4);

        let latch_corners = open_boxes[1].world_corners();
        let latch_max_y = latch_corners.iter().map(|c| c.y).fold(f32::MIN, f32::max);
        assert!(latch_max_y > open_max_y - 1e-4);

        // Front face (+forward when facing +Z) should be visible from camera at +Z when closed.
        let mut visible = 0usize;
        closed_boxes[0].emit_visible_faces(Vec3::new(2.5, 11.0, 8.0), |_, _, _, _, tex, _| {
            if tex == TextureId::ChestFront {
                visible += 1;
            }
        });
        assert_eq!(visible, 1);
    }

    #[test]
    fn chest_lid_vertical_transform_is_anchored_to_its_world_block() {
        let chest = IVec3::new(-4, 20, 7);
        let elevated_chest = IVec3::new(-4, 21, 7);
        let mut chest_boxes = Vec::new();
        let mut elevated_boxes = Vec::new();

        emit_chest_lid_boxes(chest, 0.35, 0.7, |b| chest_boxes.push(b));
        emit_chest_lid_boxes(elevated_chest, 0.35, 0.7, |b| elevated_boxes.push(b));

        for (box_at_chest, box_above) in chest_boxes.iter().zip(&elevated_boxes) {
            let corners = box_at_chest.world_corners();
            let elevated_corners = box_above.world_corners();
            for (corner, elevated_corner) in corners.iter().zip(elevated_corners) {
                assert!((elevated_corner.y - corner.y - 1.0).abs() < 1e-5);
                assert!((elevated_corner.x - corner.x).abs() < 1e-5);
                assert!((elevated_corner.z - corner.z).abs() < 1e-5);
            }
        }
    }
}
