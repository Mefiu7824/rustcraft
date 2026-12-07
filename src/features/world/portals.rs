//! Seamless dimension portals: Obsidian frame detection, 1:8 linking, plane crossing, and render views.
//! Mutates `World` and `other_dim` chunks/overrides when igniting or destroying linked portals.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;

use super::biome::{Biome, WorldGeneratorType};
use super::chunk::Chunk;
use super::constants::CHUNK_SIZE_Y;
use super::dimension::DimensionId;
use super::gen::{get_biome_at, get_height_at};
use super::world_state::World;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PortalAxis {
    /// Opening spans X (`width` blocks along +X), frame plane at constant Z.
    X,
    /// Opening spans Z (`width` blocks along +Z), frame plane at constant X.
    Z,
}

impl PortalAxis {
    #[inline(always)]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::X => 0,
            Self::Z => 1,
        }
    }

    #[inline(always)]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Z,
            _ => Self::X,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PortalFrame {
    pub dimension: DimensionId,
    /// Lowest voxel `(min_x, min_y, min_z)` of the interior air opening.
    pub origin: IVec3,
    pub width: i32,
    pub height: i32,
    pub axis: PortalAxis,
}

impl PortalFrame {
    /// World-space center of the portal opening on its mid-plane.
    #[inline]
    pub fn center(&self) -> Vec3 {
        let cy = self.origin.y as f32 + self.height as f32 * 0.5;
        match self.axis {
            PortalAxis::X => Vec3::new(
                self.origin.x as f32 + self.width as f32 * 0.5,
                cy,
                self.origin.z as f32 + 0.5,
            ),
            PortalAxis::Z => Vec3::new(
                self.origin.x as f32 + 0.5,
                cy,
                self.origin.z as f32 + self.width as f32 * 0.5,
            ),
        }
    }

    /// Four corners of the interior air opening on the portal mid-plane.
    #[inline]
    pub fn quad_corners(&self) -> [Vec3; 4] {
        let y0 = self.origin.y as f32;
        let y1 = (self.origin.y + self.height) as f32;
        match self.axis {
            PortalAxis::X => {
                let x0 = self.origin.x as f32;
                let x1 = (self.origin.x + self.width) as f32;
                let z = self.origin.z as f32 + 0.5;
                [
                    Vec3::new(x0, y0, z),
                    Vec3::new(x1, y0, z),
                    Vec3::new(x1, y1, z),
                    Vec3::new(x0, y1, z),
                ]
            }
            PortalAxis::Z => {
                let x = self.origin.x as f32 + 0.5;
                let z0 = self.origin.z as f32;
                let z1 = (self.origin.z + self.width) as f32;
                [
                    Vec3::new(x, y0, z0),
                    Vec3::new(x, y0, z1),
                    Vec3::new(x, y1, z1),
                    Vec3::new(x, y1, z0),
                ]
            }
        }
    }

    /// Signed distance of `p` from the portal's center plane (`> 0` on +Z or +X side).
    #[inline]
    pub fn plane_signed_dist(&self, p: Vec3) -> f32 {
        match self.axis {
            PortalAxis::X => p.z - (self.origin.z as f32 + 0.5),
            PortalAxis::Z => p.x - (self.origin.x as f32 + 0.5),
        }
    }

    /// Outward unit normal pointing along the portal axis (`+Z` for `Axis::X`, `+X` for `Axis::Z`).
    #[inline]
    pub fn plane_normal(&self) -> Vec3 {
        match self.axis {
            PortalAxis::X => Vec3::new(0.0, 0.0, 1.0),
            PortalAxis::Z => Vec3::new(1.0, 0.0, 0.0),
        }
    }

    /// Returns true if `p` lies inside the portal opening rectangle (with horizontal/vertical margin).
    #[inline]
    pub fn contains_point_in_opening(&self, p: Vec3, margin: f32) -> bool {
        if p.y < self.origin.y as f32 - margin
            || p.y > (self.origin.y + self.height) as f32 + margin
        {
            return false;
        }
        match self.axis {
            PortalAxis::X => {
                p.x >= self.origin.x as f32 - margin
                    && p.x <= (self.origin.x + self.width) as f32 + margin
                    && (p.z - (self.origin.z as f32 + 0.5)).abs() <= 0.65
            }
            PortalAxis::Z => {
                p.z >= self.origin.z as f32 - margin
                    && p.z <= (self.origin.z + self.width) as f32 + margin
                    && (p.x - (self.origin.x as f32 + 0.5)).abs() <= 0.65
            }
        }
    }

    /// Returns true if `pos` is one of the required Obsidian frame blocks surrounding the opening.
    #[inline]
    pub fn contains_frame_block(&self, pos: IVec3) -> bool {
        let (h, plane_coord) = match self.axis {
            PortalAxis::X => (pos.x - self.origin.x, pos.z - self.origin.z),
            PortalAxis::Z => (pos.z - self.origin.z, pos.x - self.origin.x),
        };
        if plane_coord != 0 {
            return false;
        }
        let dy = pos.y - self.origin.y;
        let top_or_bot = (dy == -1 || dy == self.height) && (0..self.width).contains(&h);
        let left_or_right = (h == -1 || h == self.width) && (0..self.height).contains(&dy);
        top_or_bot || left_or_right
    }

    #[inline]
    fn frame_bounds(&self) -> (i32, i32, i32, i32, i32, i32) {
        let min_y = self.origin.y - 1;
        let max_y = self.origin.y + self.height;
        match self.axis {
            PortalAxis::X => (
                self.origin.x - 1,
                self.origin.x + self.width,
                min_y,
                max_y,
                self.origin.z,
                self.origin.z,
            ),
            PortalAxis::Z => (
                self.origin.x,
                self.origin.x,
                min_y,
                max_y,
                self.origin.z - 1,
                self.origin.z + self.width,
            ),
        }
    }

    /// Returns true if `other`'s frame bounds overlap this frame expanded by `(h_margin, v_margin)`.
    #[inline]
    pub fn overlaps_with_margin(&self, other: &PortalFrame, h_margin: i32, v_margin: i32) -> bool {
        if self.dimension != other.dimension {
            return false;
        }
        let (ax0, ax1, ay0, ay1, az0, az1) = self.frame_bounds();
        let (bx0, bx1, by0, by1, bz0, bz1) = other.frame_bounds();
        ax0 - h_margin <= bx1
            && ax1 + h_margin >= bx0
            && ay0 - v_margin <= by1
            && ay1 + v_margin >= by0
            && az0 - h_margin <= bz1
            && az1 + h_margin >= bz0
    }

    pub fn perimeter_positions(&self) -> Vec<IVec3> {
        let step_h = match self.axis {
            PortalAxis::X => IVec3::new(1, 0, 0),
            PortalAxis::Z => IVec3::new(0, 0, 1),
        };
        let step_v = IVec3::new(0, 1, 0);
        let mut out = Vec::with_capacity(((self.width + 2) * 2 + self.height * 2) as usize);
        for h in -1..=self.width {
            out.push(self.origin + scale_iv(step_h, h) - step_v);
            out.push(self.origin + scale_iv(step_h, h) + scale_iv(step_v, self.height));
        }
        for dy in 0..self.height {
            out.push(self.origin - step_h + scale_iv(step_v, dy));
            out.push(self.origin + scale_iv(step_h, self.width) + scale_iv(step_v, dy));
        }
        out
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PortalLink {
    pub id: u32,
    pub overworld: PortalFrame,
    pub rether: PortalFrame,
}

impl PortalLink {
    #[inline]
    pub fn frame_for(&self, dim: DimensionId) -> &PortalFrame {
        match dim {
            DimensionId::Overworld => &self.overworld,
            DimensionId::Rether => &self.rether,
        }
    }

    #[inline]
    pub fn other_frame_for(&self, dim: DimensionId) -> &PortalFrame {
        match dim {
            DimensionId::Overworld => &self.rether,
            DimensionId::Rether => &self.overworld,
        }
    }

    #[inline]
    pub fn translation_from(&self, src_dim: DimensionId) -> Vec3 {
        self.other_frame_for(src_dim).center() - self.frame_for(src_dim).center()
    }

    /// Transforms a velocity vector from `src_dim` into the linked destination frame orientation.
    #[inline]
    pub fn transform_velocity(&self, src_dim: DimensionId, velocity: Vec3) -> Vec3 {
        let src_axis = self.frame_for(src_dim).axis;
        let dst_axis = self.other_frame_for(src_dim).axis;
        match (src_axis, dst_axis) {
            (PortalAxis::X, PortalAxis::Z) => Vec3::new(velocity.z, velocity.y, -velocity.x),
            (PortalAxis::Z, PortalAxis::X) => Vec3::new(-velocity.z, velocity.y, velocity.x),
            _ => velocity,
        }
    }

    /// Returns the yaw rotation delta (radians) aligning `src_dim`'s portal normal with the destination frame.
    #[inline]
    pub fn yaw_delta_from(&self, src_dim: DimensionId) -> f32 {
        let src_axis = self.frame_for(src_dim).axis;
        let dst_axis = self.other_frame_for(src_dim).axis;
        match (src_axis, dst_axis) {
            (PortalAxis::X, PortalAxis::Z) => -std::f32::consts::FRAC_PI_2,
            (PortalAxis::Z, PortalAxis::X) => std::f32::consts::FRAC_PI_2,
            _ => 0.0,
        }
    }
}

/// GPU/software portal render descriptor prepared once per visible portal per frame.
#[derive(Clone, Copy, Debug)]
pub struct PortalRenderView {
    pub portal_id: u32,
    pub quad_verts: [Vec3; 4],
    pub virtual_camera_pos: Vec3,
    pub virtual_view_proj: [[f32; 4]; 4],
    pub clip_plane: [f32; 4],
    pub dst_sky_colors: ([f32; 3], [f32; 3], [f32; 3]),
    pub dst_daylight: f32,
    pub dst_is_rether: bool,
}

fn ray_hits_triangle_segment(origin: Vec3, delta: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let pvec = delta.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-6 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = origin - a;
    let u = tvec.dot(pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = tvec.cross(e1);
    let v = delta.dot(qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(qvec) * inv_det;
    (t > 0.001 && t < 0.999).then_some(t)
}

/// Returns the normalized hit fraction `t in (0.001, 0.999)` if `origin..=target` intersects quad `q`.
pub fn ray_hits_quad_segment(origin: Vec3, target: Vec3, q: [Vec3; 4]) -> Option<f32> {
    let delta = target - origin;
    if delta.length_sq() < 1e-8 {
        return None;
    }
    ray_hits_triangle_segment(origin, delta, q[0], q[1], q[2])
        .or_else(|| ray_hits_triangle_segment(origin, delta, q[0], q[2], q[3]))
}

#[inline(always)]
fn scale_iv(v: IVec3, s: i32) -> IVec3 {
    IVec3::new(v.x * s, v.y * s, v.z * s)
}

fn portal_conflicts_with_existing(
    portals: &[PortalLink],
    dst_dim: DimensionId,
    cand: &PortalFrame,
) -> bool {
    portals
        .iter()
        .any(|p| p.frame_for(dst_dim).overlaps_with_margin(cand, 3, 2))
}

impl World {
    pub fn detect_portal_frame(&self, interior_pos: IVec3) -> Option<PortalFrame> {
        if self.get_block(interior_pos) != BlockId::Air {
            return None;
        }
        self.detect_frame_for_axis(interior_pos, PortalAxis::X)
            .or_else(|| self.detect_frame_for_axis(interior_pos, PortalAxis::Z))
    }

    fn detect_frame_for_axis(&self, seed_pos: IVec3, axis: PortalAxis) -> Option<PortalFrame> {
        let step_h = match axis {
            PortalAxis::X => IVec3::new(1, 0, 0),
            PortalAxis::Z => IVec3::new(0, 0, 1),
        };
        let step_v = IVec3::new(0, 1, 0);

        let mut min_h = 0i32;
        while min_h > -7 && self.get_block(seed_pos + scale_iv(step_h, min_h - 1)) == BlockId::Air {
            min_h -= 1;
        }
        let mut max_h = 0i32;
        while max_h < 7 && self.get_block(seed_pos + scale_iv(step_h, max_h + 1)) == BlockId::Air {
            max_h += 1;
        }
        let width = max_h - min_h + 1;
        if !(2..=6).contains(&width) {
            return None;
        }

        let mut min_y = 0i32;
        while min_y > -7 && self.get_block(seed_pos + scale_iv(step_v, min_y - 1)) == BlockId::Air {
            min_y -= 1;
        }
        let mut max_y = 0i32;
        while max_y < 7 && self.get_block(seed_pos + scale_iv(step_v, max_y + 1)) == BlockId::Air {
            max_y += 1;
        }
        let height = max_y - min_y + 1;
        if !(3..=6).contains(&height) {
            return None;
        }

        let origin = seed_pos + scale_iv(step_h, min_h) + scale_iv(step_v, min_y);
        for h in 0..width {
            for dy in 0..height {
                if self.get_block(origin + scale_iv(step_h, h) + scale_iv(step_v, dy)) != BlockId::Air {
                    return None;
                }
            }
        }
        for h in 0..width {
            if self.get_block(origin + scale_iv(step_h, h) - step_v) != BlockId::Obsidian
                || self.get_block(origin + scale_iv(step_h, h) + scale_iv(step_v, height)) != BlockId::Obsidian
            {
                return None;
            }
        }
        for dy in 0..height {
            if self.get_block(origin - step_h + scale_iv(step_v, dy)) != BlockId::Obsidian
                || self.get_block(origin + scale_iv(step_h, width) + scale_iv(step_v, dy)) != BlockId::Obsidian
            {
                return None;
            }
        }

        Some(PortalFrame {
            dimension: self.active_dimension,
            origin,
            width,
            height,
            axis,
        })
    }

    pub fn try_ignite_portal(&mut self, interior_pos: IVec3) -> Option<u32> {
        let src = self.detect_portal_frame(interior_pos)?;
        let active_dim = self.active_dimension;
        if self
            .portals
            .iter()
            .any(|p| p.frame_for(active_dim).overlaps_with_margin(&src, 0, 0))
        {
            return None;
        }

        let dst_dim = active_dim.opposite();
        let (base_x, base_z) = match (active_dim, dst_dim) {
            (DimensionId::Overworld, DimensionId::Rether) => {
                (src.origin.x.div_euclid(8), src.origin.z.div_euclid(8))
            }
            (DimensionId::Rether, DimensionId::Overworld) => (src.origin.x * 8, src.origin.z * 8),
            _ => (src.origin.x, src.origin.z),
        };

        let mut last_chunk = (base_x >> 4, base_z >> 4);
        self.ensure_other_dim_chunks_sync(last_chunk.0, last_chunk.1, 2);

        let base_y = self.find_safe_portal_y_in_other_dim(dst_dim, base_x, base_z, src.height);
        let mut dst = PortalFrame {
            dimension: dst_dim,
            origin: IVec3::new(base_x, base_y, base_z),
            width: src.width,
            height: src.height,
            axis: src.axis,
        };

        if portal_conflicts_with_existing(&self.portals, dst_dim, &dst) {
            let step = src.width + 4;
            'spiral: for ring in 1i32..=6 {
                for dz in -ring..=ring {
                    for dx in -ring..=ring {
                        if dx.abs() != ring && dz.abs() != ring {
                            continue;
                        }
                        let cx_pos = base_x + dx * step;
                        let cz_pos = base_z + dz * step;
                        let chunk_key = (cx_pos >> 4, cz_pos >> 4);
                        if chunk_key != last_chunk {
                            self.ensure_other_dim_chunks_sync(chunk_key.0, chunk_key.1, 2);
                            last_chunk = chunk_key;
                        }
                        let cy_pos =
                            self.find_safe_portal_y_in_other_dim(dst_dim, cx_pos, cz_pos, src.height);
                        let cand = PortalFrame {
                            dimension: dst_dim,
                            origin: IVec3::new(cx_pos, cy_pos, cz_pos),
                            width: src.width,
                            height: src.height,
                            axis: src.axis,
                        };
                        if !portal_conflicts_with_existing(&self.portals, dst_dim, &cand) {
                            dst = cand;
                            break 'spiral;
                        }
                    }
                }
            }
        }

        self.build_portal_in_other_dim(&dst);

        let id = self.next_portal_id.max(1);
        self.next_portal_id = id + 1;
        let link = match active_dim {
            DimensionId::Overworld => PortalLink { id, overworld: src, rether: dst },
            DimensionId::Rether => PortalLink { id, overworld: dst, rether: src },
        };
        self.portals.push(link);
        crate::log_info!(
            "PORTAL",
            "Ignited seamless portal #{} ({:?} {:?} -> {:?} {:?})",
            id, active_dim, src.origin, dst_dim, dst.origin
        );
        Some(id)
    }

    pub fn invalidate_portals_touching(&mut self, pos: IVec3) {
        let dim = self.active_dimension;
        let mut broken = Vec::new();
        self.portals.retain(|link| {
            if link.frame_for(dim).contains_frame_block(pos) {
                broken.push(*link);
                false
            } else {
                true
            }
        });
        for link in &broken {
            self.destroy_portal_in_other_dim(link.other_frame_for(dim));
        }
        if !broken.is_empty() {
            crate::log_info!("PORTAL", "Portal broken by block change at {:?}", pos);
        }
    }

    fn destroy_portal_in_other_dim(&mut self, frame: &PortalFrame) {
        for pos in frame.perimeter_positions() {
            let (cx, cz, _, _) = Self::world_to_chunk(pos.x, pos.z);
            let should_clear = if self.other_dim.chunks.contains_key(&(cx, cz)) {
                self.get_other_dim_block(pos) == BlockId::Obsidian
            } else {
                true
            };
            if should_clear {
                self.set_other_dim_block(pos, BlockId::Air);
            }
        }
    }

    fn ensure_other_dim_chunks_sync(&mut self, center_cx: i32, center_cz: i32, radius: i32) {
        let dst_dim = self.other_dim.dimension;
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                let key = (center_cx + dx, center_cz + dz);
                if !self.other_dim.chunks.contains_key(&key) {
                    let mut chunk = Chunk::generate_for_dimension(
                        key.0,
                        key.1,
                        self.seed,
                        self.generator_type,
                        dst_dim,
                    );
                    self.other_dim.apply_block_overrides(&mut chunk);
                    self.other_dim.index_chunk_lights(&chunk);
                    self.other_dim.chunks.insert(key, chunk);
                }
            }
        }
    }

    pub(super) fn get_other_dim_block(&self, pos: IVec3) -> BlockId {
        if (pos.y as u32) >= CHUNK_SIZE_Y as u32 {
            return BlockId::Air;
        }
        let (cx, cz, lx, lz) = Self::world_to_chunk(pos.x, pos.z);
        self.other_dim
            .chunks
            .get(&(cx, cz))
            .map_or(BlockId::Air, |c| c.get_local(lx, pos.y, lz))
    }

    fn set_other_dim_block(&mut self, pos: IVec3, block: BlockId) {
        if (pos.y as u32) >= CHUNK_SIZE_Y as u32 {
            return;
        }
        let (cx, cz, lx, lz) = Self::world_to_chunk(pos.x, pos.z);
        self.other_dim
            .block_overrides
            .entry((cx, cz))
            .or_default()
            .insert(pos, block.to_u8());
        if let Some(chunk) = self.other_dim.chunks.get_mut(&(cx, cz)) {
            chunk.set_local(lx, pos.y, lz, block);
            chunk.dirty = true;
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if let Some(nb) = self.other_dim.chunks.get_mut(&(cx + dx, cz + dz)) {
                    nb.dirty = true;
                }
            }
        }
    }

    fn find_safe_portal_y_in_other_dim(
        &self,
        dst_dim: DimensionId,
        wx: i32,
        wz: i32,
        height: i32,
    ) -> i32 {
        let max_y = (CHUNK_SIZE_Y - height - 3).max(4);
        match dst_dim {
            DimensionId::Rether => {
                for y in 18..=44.min(max_y) {
                    let floor = self.get_other_dim_block(IVec3::new(wx, y - 1, wz));
                    let head = self.get_other_dim_block(IVec3::new(wx, y, wz));
                    let above = self.get_other_dim_block(IVec3::new(wx, y + 1, wz));
                    if floor.is_solid() && head == BlockId::Air && above == BlockId::Air {
                        return y;
                    }
                }
                24.min(max_y)
            }
            DimensionId::Overworld => {
                if self.generator_type == WorldGeneratorType::Superflat {
                    return 4;
                }
                if self.generator_type == WorldGeneratorType::Void {
                    return 32.min(max_y);
                }
                let (biome, cont) = get_biome_at(wx, wz, self.seed);
                let h = get_height_at(wx, wz, self.seed, biome, cont);
                let mut best_y = (h + 1).clamp(21, max_y);
                for y in (2..max_y).rev() {
                    if self.get_other_dim_block(IVec3::new(wx, y, wz)).is_solid() {
                        best_y = (y + 1).clamp(21, max_y);
                        break;
                    }
                }
                if matches!(biome, Biome::Ocean | Biome::DeepOcean) {
                    best_y = 21.min(max_y);
                }
                best_y
            }
        }
    }

    fn build_portal_in_other_dim(&mut self, frame: &PortalFrame) {
        let (step_h, step_d) = match frame.axis {
            PortalAxis::X => (IVec3::new(1, 0, 0), IVec3::new(0, 0, 1)),
            PortalAxis::Z => (IVec3::new(0, 0, 1), IVec3::new(1, 0, 0)),
        };
        let step_v = IVec3::new(0, 1, 0);
        let pad_block = if frame.dimension == DimensionId::Rether {
            BlockId::RetherBricks
        } else {
            BlockId::Obsidian
        };

        // Carve walkout space & ensure safe platform on both sides of the opening
        for d in -2..=2 {
            for h in -1..=frame.width {
                let floor_pos = frame.origin + scale_iv(step_h, h) + scale_iv(step_d, d) - step_v;
                if !self.get_other_dim_block(floor_pos).is_solid() {
                    self.set_other_dim_block(floor_pos, pad_block);
                }
                for dy in 0..=frame.height {
                    let pos = frame.origin + scale_iv(step_h, h) + scale_iv(step_d, d) + scale_iv(step_v, dy);
                    self.set_other_dim_block(pos, BlockId::Air);
                }
            }
        }

        // Stamp full Obsidian perimeter around opening
        for pos in frame.perimeter_positions() {
            self.set_other_dim_block(pos, BlockId::Obsidian);
        }
    }
}
