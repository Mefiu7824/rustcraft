//! Seamless portal render view collection, dual-dimension mesh scheduling, and software portal rasterization.
//! Zero platform `#[cfg]` and zero per-pixel heap allocations.

use crate::core::math::{Mat4, Vec3};
use crate::features::entities::mob::{emit_mob_boxes, Mob};
use crate::features::meshing::{Triangle, Vertex};
use crate::features::net::RemotePlayer;
use crate::features::physics::STANDING_EYE_OFFSET;
use crate::features::player::Camera;
use crate::features::rendering::atlas::{TextureAtlas, TextureId};
use crate::features::rendering::emit_player_model_parts;
use crate::features::world::{DimensionId, PortalAxis, PortalRenderView, World};

use super::clip::{
    clip_near_ao, edge, orient_screen_triangle, pack_color, project_to_screen_ao, to_clip_ao,
};
use super::raster::shade_and_write_pixel;
use super::types::Renderer;
use super::world::FrustumPlanes;

const MAX_PORTAL_RENDER_MOBS: usize = 24;
const MAX_PORTAL_MOB_DIST_SQ: f32 = 40.0 * 40.0;

/// Collects destination-dimension mob triangles visible through each active portal view.
/// Caps to the 24 nearest live mobs within 40 blocks on the visible side of each portal clip plane.
pub(super) fn populate_portal_mob_tris(
    views: &[PortalRenderView],
    portal_mobs: &[Mob],
    out: &mut [Vec<Triangle>; 2],
) {
    out[0].clear();
    out[1].clear();
    if views.is_empty() || portal_mobs.is_empty() {
        return;
    }

    let mut candidates: Vec<(f32, usize)> = Vec::with_capacity(portal_mobs.len().min(64));
    for (p_idx, pv) in views.iter().take(2).enumerate() {
        let cp = pv.clip_plane;
        let plane_dist = |p: Vec3| p.x * cp[0] + p.y * cp[1] + p.z * cp[2] + cp[3];
        candidates.clear();

        for (mob_idx, mob) in portal_mobs.iter().enumerate() {
            if mob.is_dead {
                continue;
            }
            let center = mob.center_pos();
            let dist_sq = (center - pv.virtual_camera_pos).length_sq();
            if dist_sq > MAX_PORTAL_MOB_DIST_SQ {
                continue;
            }
            // DLACZEGO: Allow a small margin (-1.2) for mob bounding radius so mobs standing right
            // on the destination threshold are clipped per-triangle/per-pixel rather than popping out.
            if plane_dist(center) < -1.2 {
                continue;
            }
            candidates.push((dist_sq, mob_idx));
        }

        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        let block_light = if pv.dst_is_rether { 0.15 } else { 0.0 };
        let dst_tris = &mut out[p_idx];
        for &(_, mob_idx) in candidates.iter().take(MAX_PORTAL_RENDER_MOBS) {
            let mob = &portal_mobs[mob_idx];
            emit_mob_boxes(mob, |b| {
                b.emit_visible_faces(pv.virtual_camera_pos, |p0, p1, p2, p3, tex, shade| {
                    dst_tris.push(Triangle {
                        v0: Vertex::lit(p0, (0.0, 1.0), shade, 1.0, block_light),
                        v1: Vertex::lit(p1, (1.0, 1.0), shade, 1.0, block_light),
                        v2: Vertex::lit(p2, (1.0, 0.0), shade, 1.0, block_light),
                        texture: tex,
                    });
                    dst_tris.push(Triangle {
                        v0: Vertex::lit(p0, (0.0, 1.0), shade, 1.0, block_light),
                        v1: Vertex::lit(p2, (1.0, 0.0), shade, 1.0, block_light),
                        v2: Vertex::lit(p3, (0.0, 0.0), shade, 1.0, block_light),
                        texture: tex,
                    });
                });
            });
        }
    }
}

/// Appends destination-dimension remote player triangles visible through each active portal view.
/// Does not clear `out`, preserving any portal mob triangles populated earlier.
pub(super) fn populate_portal_player_tris(
    views: &[PortalRenderView],
    portal_players: &[&RemotePlayer],
    out: &mut [Vec<Triangle>; 2],
) {
    if views.is_empty() || portal_players.is_empty() {
        return;
    }

    for (p_idx, pv) in views.iter().take(2).enumerate() {
        let cp = pv.clip_plane;
        let plane_dist = |p: Vec3| p.x * cp[0] + p.y * cp[1] + p.z * cp[2] + cp[3];
        let dst_dim = if pv.dst_is_rether {
            DimensionId::Rether.to_u8()
        } else {
            DimensionId::Overworld.to_u8()
        };
        let block_light = if pv.dst_is_rether { 0.15 } else { 0.0 };
        let dst_tris = &mut out[p_idx];

        for &rp in portal_players {
            if rp.is_dead || rp.dimension != dst_dim {
                continue;
            }
            let feet_pos = Vec3::new(rp.pos.x, rp.pos.y - STANDING_EYE_OFFSET, rp.pos.z);
            let center = feet_pos + Vec3::new(0.0, 0.9, 0.0);
            if (center - pv.virtual_camera_pos).length_sq() > MAX_PORTAL_MOB_DIST_SQ {
                continue;
            }
            if plane_dist(center) < -1.2 {
                continue;
            }
            emit_player_model_parts(
                feet_pos,
                rp.yaw,
                rp.pitch,
                rp.walk_phase,
                0.0,
                rp.is_sneaking,
                rp.held_item,
                &rp.armor,
                |part| {
                    let half = Vec3::new(part.size.x * 0.5, part.size.y * 0.5, part.size.z * 0.5);
                    let pt = |sx: f32, sy: f32, sz: f32| -> Vec3 {
                        part.origin
                            + part.right * (part.center.x + sx * half.x)
                            + part.up * (part.center.y + sy * half.y)
                            + part.forward * (part.center.z + sz * half.z)
                    };
                    let faces = [
                        (pt(-1.0, -1.0, 1.0), pt(1.0, -1.0, 1.0), pt(1.0, 1.0, 1.0), pt(-1.0, 1.0, 1.0), part.tex_front, 0.85),
                        (pt(1.0, -1.0, -1.0), pt(-1.0, -1.0, -1.0), pt(-1.0, 1.0, -1.0), pt(1.0, 1.0, -1.0), part.tex_back, 0.85),
                        (pt(1.0, -1.0, 1.0), pt(1.0, -1.0, -1.0), pt(1.0, 1.0, -1.0), pt(1.0, 1.0, 1.0), part.tex_right, 0.70),
                        (pt(-1.0, -1.0, -1.0), pt(-1.0, -1.0, 1.0), pt(-1.0, 1.0, 1.0), pt(-1.0, 1.0, -1.0), part.tex_left, 0.70),
                        (pt(-1.0, 1.0, 1.0), pt(1.0, 1.0, 1.0), pt(1.0, 1.0, -1.0), pt(-1.0, 1.0, -1.0), part.tex_top, 1.00),
                        (pt(-1.0, -1.0, -1.0), pt(1.0, -1.0, -1.0), pt(1.0, -1.0, 1.0), pt(-1.0, -1.0, 1.0), part.tex_bottom, 0.50),
                    ];
                    for (p0, p1, p2, p3, tex, shade) in faces {
                        let normal = (p3 - p0).cross(p1 - p0);
                        let face_center = (p0 + p1 + p2 + p3) * 0.25;
                        if (face_center - pv.virtual_camera_pos).dot(normal) >= 0.0 {
                            continue;
                        }
                        // DLACZEGO: `PlayerBoxPart` uses a left-handed local basis (`up x right = +forward`),
                        // so `(p0, p3, p2)` / `(p0, p2, p1)` gives outward CCW winding for both SW & WGPU.
                        dst_tris.push(Triangle {
                            v0: Vertex::lit(p0, (0.0, 1.0), shade, 1.0, block_light),
                            v1: Vertex::lit(p3, (0.0, 0.0), shade, 1.0, block_light),
                            v2: Vertex::lit(p2, (1.0, 0.0), shade, 1.0, block_light),
                            texture: tex,
                        });
                        dst_tris.push(Triangle {
                            v0: Vertex::lit(p0, (0.0, 1.0), shade, 1.0, block_light),
                            v1: Vertex::lit(p2, (1.0, 0.0), shade, 1.0, block_light),
                            v2: Vertex::lit(p1, (1.0, 1.0), shade, 1.0, block_light),
                            texture: tex,
                        });
                    }
                },
            );
        }
    }
}

/// Returns `true` if the segment from `origin` to `target` intersects any active portal opening quad.
pub fn is_segment_blocked_by_portal_views(
    origin: Vec3,
    target: Vec3,
    views: &[PortalRenderView],
) -> bool {
    views
        .iter()
        .any(|pv| crate::features::world::ray_hits_quad_segment(origin, target, pv.quad_verts).is_some())
}

#[allow(clippy::too_many_arguments)]
fn raster_portal_triangles(
    tris: &[Triangle],
    vp: &Mat4,
    cp: [f32; 4],
    mask_id: u8,
    mask_bounds: (i32, i32, i32, i32),
    width: usize,
    height: usize,
    textures: &TextureAtlas,
    portal_mask: &[u8],
    color_buffer: &mut [u32],
    depth_buffer: &mut [f32],
    fog_dist: f32,
    dst_daylight: f32,
    fog_col: [f32; 3],
    brightness: f32,
) {
    let (mask_min_x, mask_max_x, mask_min_y, mask_max_y) = mask_bounds;
    let plane_dist = |p: Vec3| p.x * cp[0] + p.y * cp[1] + p.z * cp[2] + cp[3];

    for tri in tris {
        if plane_dist(tri.v0.pos) < 0.0
            && plane_dist(tri.v1.pos) < 0.0
            && plane_dist(tri.v2.pos) < 0.0
        {
            continue;
        }
        let c0 = to_clip_ao(tri.v0, vp);
        let c1 = to_clip_ao(tri.v1, vp);
        let c2 = to_clip_ao(tri.v2, vp);
        let (clipped, clipped_len) = clip_near_ao(&[c0, c1, c2]);
        if clipped_len < 3 {
            continue;
        }
        let tex = textures.get(tri.texture);
        let transparent = matches!(tri.texture, TextureId::Water | TextureId::Glass);
        let is_water = tri.texture == TextureId::Water;

        for i in 1..clipped_len - 1 {
            let sa = project_to_screen_ao(&clipped[0], width, height);
            let sb = project_to_screen_ao(&clipped[i], width, height);
            let sc = project_to_screen_ao(&clipped[i + 1], width, height);
            let Some((sa, sb, sc, area)) = orient_screen_triangle(sa, sb, sc, tri.texture) else {
                continue;
            };
            let min_x = (sa.x.min(sb.x).min(sc.x).floor() as i32).max(mask_min_x);
            let max_x = (sa.x.max(sb.x).max(sc.x).ceil() as i32).min(mask_max_x);
            let min_y = (sa.y.min(sb.y).min(sc.y).floor() as i32).max(mask_min_y);
            let max_y = (sa.y.max(sb.y).max(sc.y).ceil() as i32).min(mask_max_y);
            if min_x > max_x || min_y > max_y {
                continue;
            }
            let inv_area = 1.0 / area;
            for py in min_y..=max_y {
                let row = py as usize * width;
                let fy = py as f32 + 0.5;
                for px in min_x..=max_x {
                    let idx = row + px as usize;
                    if portal_mask[idx] != mask_id {
                        continue;
                    }
                    let fx = px as f32 + 0.5;
                    let w0 = edge(sb.x, sb.y, sc.x, sc.y, fx, fy);
                    let w1 = edge(sc.x, sc.y, sa.x, sa.y, fx, fy);
                    let w2 = edge(sa.x, sa.y, sb.x, sb.y, fx, fy);
                    if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                        shade_and_write_pixel(
                            px,
                            row,
                            w0,
                            w1,
                            w2,
                            inv_area,
                            &sa,
                            &sb,
                            &sc,
                            transparent,
                            is_water,
                            false,
                            0.0,
                            tex,
                            color_buffer,
                            depth_buffer,
                            fog_dist,
                            dst_daylight,
                            fog_col,
                            brightness,
                        );
                    }
                }
            }
        }
    }
}

/// Applies an animated wobbly, slightly blurred gelatinous optical filter strictly inside
/// the active portal opening pixels (`portal_mask[idx] == mask_id`). Zero per-frame allocations.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_portal_jelly_filter(
    color_buffer: &mut [u32],
    scratch: &mut Vec<u32>,
    portal_mask: &[u8],
    mask_id: u8,
    mask_bounds: (i32, i32, i32, i32),
    width: usize,
    height: usize,
    total_time: f32,
    dst_is_rether: bool,
) {
    let total_px = width.saturating_mul(height);
    if total_px == 0 || color_buffer.len() < total_px || portal_mask.len() < total_px {
        return;
    }
    let (mask_min_x, mask_max_x, mask_min_y, mask_max_y) = mask_bounds;
    let x0 = mask_min_x.clamp(0, width as i32 - 1);
    let x1 = mask_max_x.clamp(0, width as i32 - 1);
    let y0 = mask_min_y.clamp(0, height as i32 - 1);
    let y1 = mask_max_y.clamp(0, height as i32 - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }

    if scratch.len() < total_px {
        scratch.resize(total_px, 0);
    }
    let ux0 = x0 as usize;
    let ux1 = x1 as usize;
    for py in y0..=y1 {
        let row = py as usize * width;
        scratch[row + ux0..=row + ux1].copy_from_slice(&color_buffer[row + ux0..=row + ux1]);
    }

    let inv_w = 1.0 / (width.max(1) as f32);
    let inv_h = 1.0 / (height.max(1) as f32);
    let amp = (height as f32 * 0.0055).clamp(2.0, 6.0);
    let blur_r = ((height as f32 / 360.0).clamp(1.0, 2.5) * 1.8).round() as i32;
    let (tint_r, tint_g, tint_b) = if dst_is_rether {
        (194u32, 92u32, 235u32)
    } else {
        (148u32, 122u32, 240u32)
    };

    let sample_portal = |sx: i32, sy: i32, fallback: u32| -> u32 {
        let cx = sx.clamp(x0, x1);
        let cy = sy.clamp(y0, y1);
        let s_idx = cy as usize * width + cx as usize;
        if portal_mask[s_idx] == mask_id {
            scratch[s_idx]
        } else {
            fallback
        }
    };

    for py in y0..=y1 {
        let row = py as usize * width;
        let uy = (py as f32 + 0.5) * inv_h;
        for px in x0..=x1 {
            let idx = row + px as usize;
            if portal_mask[idx] != mask_id {
                continue;
            }
            let ux = (px as f32 + 0.5) * inv_w;
            let w1 = (uy * 17.0 + total_time * 2.15 + (ux * 9.0 - total_time * 1.35).sin() * 1.35)
                .sin();
            let w2 = (ux * 15.0 - total_time * 1.85 + (uy * 11.0 + total_time * 1.15).cos() * 1.30)
                .cos();
            let w3 = ((ux + uy) * 23.0 + total_time * 2.85).sin() * 0.45;
            let bx = px + ((w1 + w3) * amp).round() as i32;
            let by = py + ((w2 - w3) * amp).round() as i32;

            let orig = scratch[idx];
            let c = sample_portal(bx, by, orig);
            let l = sample_portal(bx - blur_r, by, c);
            let r = sample_portal(bx + blur_r, by, c);
            let u = sample_portal(bx, by - blur_r, c);
            let d = sample_portal(bx, by + blur_r, c);

            let cr = (((c >> 16) & 0xFF) * 4
                + ((l >> 16) & 0xFF)
                + ((r >> 16) & 0xFF)
                + ((u >> 16) & 0xFF)
                + ((d >> 16) & 0xFF))
                >> 3;
            let cg = (((c >> 8) & 0xFF) * 4
                + ((l >> 8) & 0xFF)
                + ((r >> 8) & 0xFF)
                + ((u >> 8) & 0xFF)
                + ((d >> 8) & 0xFF))
                >> 3;
            let cb = ((c & 0xFF) * 4
                + (l & 0xFF)
                + (r & 0xFF)
                + (u & 0xFF)
                + (d & 0xFF))
                >> 3;

            let sheen = (0.055
                + 0.035 * (ux * 13.0 - uy * 19.0 + total_time * 2.4).sin())
            .clamp(0.0, 0.25);
            let a = (sheen * 256.0) as u32;
            let inv_a = 256 - a;
            let fr = (cr * inv_a + tint_r * a) >> 8;
            let fg = (cg * inv_a + tint_g * a) >> 8;
            let fb = (cb * inv_a + tint_b * a) >> 8;
            color_buffer[idx] = (fr << 16) | (fg << 8) | fb;
        }
    }
}

impl Renderer {
    pub fn collect_portal_views(
        &self,
        world: &World,
        camera: &Camera,
        proj: &Mat4,
        view_proj: &Mat4,
    ) -> Vec<PortalRenderView> {
        if world.portals.is_empty() {
            return Vec::new();
        }
        let active_dim = world.active_dimension;
        let other_dim = world.other_dim.dimension;
        let dst_sky_colors = world.sky_colors_for(other_dim);
        let dst_daylight = world.sunlight_factor_for(other_dim);
        let dst_is_rether = other_dim == DimensionId::Rether;

        let mut candidates: Vec<(f32, &crate::features::world::PortalLink)> = world
            .portals
            .iter()
            .filter_map(|link| {
                let src = link.frame_for(active_dim);
                let dist_sq = (src.center() - camera.position).length_sq();
                if dist_sq <= 48.0 * 48.0 {
                    Some((dist_sq, link))
                } else {
                    None
                }
            })
            .collect();
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));

        let cam_forward = camera.forward();
        let mut views = Vec::with_capacity(2);
        for (_, link) in candidates {
            if views.len() >= 2 {
                break;
            }
            let src = link.frame_for(active_dim);
            let dst = link.other_frame_for(active_dim);
            let signed_dist = src.plane_signed_dist(camera.position);
            let n = src.plane_normal();
            let n_inward = if signed_dist.abs() > 1e-4 {
                if signed_dist > 0.0 { -n } else { n }
            } else if cam_forward.dot(n) >= 0.0 {
                n
            } else {
                -n
            };
            let cam_dist = signed_dist.abs();
            // DLACZEGO: Near plane sits at 0.05 (diagonal frustum corners reach ~0.11 at sprint FOV).
            // Pushing the mask quad inward up to 0.24 blocks (< 0.5 frame half-depth) prevents gray screen-edge clipping.
            let push = (0.24 - cam_dist).clamp(0.0, 0.24);
            let shift = n_inward * push;
            let axis_h = match src.axis {
                PortalAxis::X => Vec3::new(1.0, 0.0, 0.0),
                PortalAxis::Z => Vec3::new(0.0, 0.0, 1.0),
            };
            let axis_v = Vec3::new(0.0, 1.0, 0.0);
            let pad = 0.004;
            let raw = src.quad_corners();
            let quad_verts = [
                raw[0] - axis_h * pad - axis_v * pad + shift,
                raw[1] + axis_h * pad - axis_v * pad + shift,
                raw[2] + axis_h * pad + axis_v * pad + shift,
                raw[3] - axis_h * pad + axis_v * pad + shift,
            ];
            let in_front = quad_verts
                .iter()
                .any(|&v| (v - camera.position).dot(cam_forward) > 0.05)
                || (src.center() - camera.position).length_sq() < 6.0;
            if !in_front {
                continue;
            }
            let any_visible = quad_verts.iter().any(|&v| {
                let c = view_proj.transform_point(v);
                c[3] > 0.01
                    && c[0].abs() <= c[3] * 1.4
                    && c[1].abs() <= c[3] * 1.4
            });
            if !any_visible && (src.center() - camera.position).length_sq() > 9.0 {
                continue;
            }

            let delta = dst.center() - src.center();
            let mut virtual_cam = camera.clone();
            virtual_cam.position = camera.position + delta;
            let virtual_vp = proj.mul(&virtual_cam.view_matrix());
            let m = &virtual_vp.m;
            let virtual_view_proj = [
                [m[0], m[1], m[2], m[3]],
                [m[4], m[5], m[6], m[7]],
                [m[8], m[9], m[10], m[11]],
                [m[12], m[13], m[14], m[15]],
            ];

            // DLACZEGO: Oblique clip plane on the destination portal plane discards destination blocks
            // behind the viewer side of the portal so they cannot occlude the portal opening.
            let dst_c = dst.center();
            let clip_plane = [
                n_inward.x,
                n_inward.y,
                n_inward.z,
                -n_inward.dot(dst_c) + 0.02,
            ];

            views.push(PortalRenderView {
                portal_id: link.id,
                quad_verts,
                virtual_camera_pos: virtual_cam.position,
                virtual_view_proj,
                clip_plane,
                dst_sky_colors,
                dst_daylight,
                dst_is_rether,
            });
        }

        views
    }

    pub(super) fn prune_other_dim_caches_if_needed(&mut self, world: &World) {
        let needs_prune = world.other_dim.chunk_unload_version != self.portal_synced_unload_version
            || world.other_dim.chunks.len() < self.last_portal_chunk_count;
        if needs_prune {
            self.portal_mesh_cache
                .retain(|k, _| world.other_dim.chunks.contains_key(k));
            self.portal_chunk_spawn_times
                .retain(|k, _| world.other_dim.chunks.contains_key(k));
            self.portal_pending_mesh_keys
                .retain(|k| world.other_dim.chunks.contains_key(k));
            if self.gpu.is_active() {
                let unloaded = &mut self.portal_unloaded_gpu_keys;
                self.portal_gpu_mesh_tris.retain(|k, _| {
                    if world.other_dim.chunks.contains_key(k) {
                        true
                    } else {
                        unloaded.push(*k);
                        false
                    }
                });
            }
            self.portal_synced_unload_version = world.other_dim.chunk_unload_version;
        }
        self.last_portal_chunk_count = world.other_dim.chunks.len();
    }

    pub(super) fn prepare_other_dim_meshes(
        &mut self,
        world: &mut World,
        portal_views: &[PortalRenderView],
    ) {
        self.prune_other_dim_caches_if_needed(world);

        if !self.portal_chunk_spawn_times.is_empty() {
            if !self.chunk_anim {
                self.portal_chunk_spawn_times.clear();
            } else {
                let now = self.total_time;
                self.portal_chunk_spawn_times.retain(|_, &mut t| now - t < 0.40);
            }
        }

        let gpu_active = self.gpu.is_active();
        let to_build: Vec<(i32, i32)> = world
            .other_dim
            .chunks
            .iter()
            .filter_map(|(&key, chunk)| {
                if self.portal_pending_mesh_keys.contains(&key) {
                    return None;
                }
                let is_unmeshed = !self.portal_mesh_cache.contains_key(&key)
                    && (!gpu_active || !self.portal_gpu_mesh_tris.contains_key(&key));
                (chunk.dirty || is_unmeshed).then_some(key)
            })
            .take(16)
            .collect();

        for key in to_build {
            if let Some(chunk) = world.other_dim.chunks.get_mut(&key) {
                chunk.dirty = false;
            }
            if let Some(job) = world.create_other_dim_mesh_job(key) {
                if self.async_mesher.submit_job(job) {
                    self.portal_pending_mesh_keys.insert(key);
                } else if let Some(chunk) = world.other_dim.chunks.get_mut(&key) {
                    chunk.dirty = true;
                }
            }
        }

        let portal_frustums: Vec<FrustumPlanes> = portal_views
            .iter()
            .map(|pv| {
                let vp = Mat4 {
                    m: [
                        pv.virtual_view_proj[0][0], pv.virtual_view_proj[0][1], pv.virtual_view_proj[0][2], pv.virtual_view_proj[0][3],
                        pv.virtual_view_proj[1][0], pv.virtual_view_proj[1][1], pv.virtual_view_proj[1][2], pv.virtual_view_proj[1][3],
                        pv.virtual_view_proj[2][0], pv.virtual_view_proj[2][1], pv.virtual_view_proj[2][2], pv.virtual_view_proj[2][3],
                        pv.virtual_view_proj[3][0], pv.virtual_view_proj[3][1], pv.virtual_view_proj[3][2], pv.virtual_view_proj[3][3],
                    ],
                };
                FrustumPlanes::from_view_proj(&vp)
            })
            .collect();

        self.portal_visible_keys.clear();
        for &key in world.other_dim.chunks.keys() {
            if portal_frustums.iter().any(|f| f.chunk_visible(key)) {
                self.portal_visible_keys.push(key);
            }
        }
    }

    pub(super) fn render_software_portals(
        &mut self,
        views: &[PortalRenderView],
        main_view_proj: &Mat4,
        camera_pitch: f32,
    ) {
        if views.is_empty() {
            return;
        }
        let width = self.width;
        let height = self.height;
        let total_px = width * height;
        if self.portal_mask.len() != total_px {
            self.portal_mask.resize(total_px, 0);
        }
        if self.portal_quad_depth.len() != total_px {
            self.portal_quad_depth.resize(total_px, f32::INFINITY);
        }
        self.portal_mask.fill(0);

        let fog_dist = if self.fog_enabled {
            (self.render_distance as f32 * 16.0).max(32.0)
        } else {
            0.0
        };

        for (p_idx, pv) in views.iter().enumerate() {
            let mask_id = (p_idx + 1) as u8;
            let q = pv.quad_verts;
            let quad_tris = [
                (q[0], q[1], q[2]),
                (q[0], q[2], q[3]),
                (q[0], q[2], q[1]),
                (q[0], q[3], q[2]),
            ];

            let mut mask_min_x = width as i32;
            let mut mask_max_x = -1i32;
            let mut mask_min_y = height as i32;
            let mut mask_max_y = -1i32;

            for &(v0, v1, v2) in &quad_tris {
                let c0 = to_clip_ao(Vertex::new(v0, (0.0, 0.0), 1.0), main_view_proj);
                let c1 = to_clip_ao(Vertex::new(v1, (0.0, 0.0), 1.0), main_view_proj);
                let c2 = to_clip_ao(Vertex::new(v2, (0.0, 0.0), 1.0), main_view_proj);
                let (clipped, clipped_len) = clip_near_ao(&[c0, c1, c2]);
                if clipped_len < 3 {
                    continue;
                }
                for i in 1..clipped_len - 1 {
                    let sa = project_to_screen_ao(&clipped[0], width, height);
                    let sb = project_to_screen_ao(&clipped[i], width, height);
                    let sc = project_to_screen_ao(&clipped[i + 1], width, height);
                    let area = edge(sa.x, sa.y, sb.x, sb.y, sc.x, sc.y);
                    if area <= 0.0 {
                        continue;
                    }
                    let min_x = sa.x.min(sb.x).min(sc.x).floor().max(0.0) as i32;
                    let max_x = sa.x.max(sb.x).max(sc.x).ceil().min(width as f32 - 1.0) as i32;
                    let min_y = sa.y.min(sb.y).min(sc.y).floor().max(0.0) as i32;
                    let max_y = sa.y.max(sb.y).max(sc.y).ceil().min(height as f32 - 1.0) as i32;
                    if min_x > max_x || min_y > max_y {
                        continue;
                    }
                    let inv_area = 1.0 / area;
                    for py in min_y..=max_y {
                        let fy = py as f32 + 0.5;
                        for px in min_x..=max_x {
                            let fx = px as f32 + 0.5;
                            let w0 = edge(sb.x, sb.y, sc.x, sc.y, fx, fy);
                            let w1 = edge(sc.x, sc.y, sa.x, sa.y, fx, fy);
                            let w2 = edge(sa.x, sa.y, sb.x, sb.y, fx, fy);
                            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                                let inv_w = (w0 * sa.inv_w + w1 * sb.inv_w + w2 * sc.inv_w) * inv_area;
                                if inv_w > 0.0 {
                                    let depth = 1.0 / inv_w;
                                    let idx = py as usize * width + px as usize;
                                    if depth <= self.depth_buffer[idx] {
                                        self.portal_mask[idx] = mask_id;
                                        self.portal_quad_depth[idx] = depth;
                                        mask_min_x = mask_min_x.min(px);
                                        mask_max_x = mask_max_x.max(px);
                                        mask_min_y = mask_min_y.min(py);
                                        mask_max_y = mask_max_y.max(py);
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if mask_min_x > mask_max_x || mask_min_y > mask_max_y {
                continue;
            }

            let (sky_top, sky_bot, fog_col) = pv.dst_sky_colors;
            let max_h = height.max(1) as f32;
            for py in mask_min_y..=mask_max_y {
                let t = ((py as f32 / max_h) + camera_pitch * 0.05).clamp(0.0, 1.0);
                let sky_packed = pack_color(
                    sky_top[0] + (sky_bot[0] - sky_top[0]) * t,
                    sky_top[1] + (sky_bot[1] - sky_top[1]) * t,
                    sky_top[2] + (sky_bot[2] - sky_top[2]) * t,
                );
                let row = py as usize * width;
                for px in mask_min_x..=mask_max_x {
                    let idx = row + px as usize;
                    if self.portal_mask[idx] == mask_id {
                        self.depth_buffer[idx] = f32::INFINITY;
                        self.color_buffer[idx] = sky_packed;
                    }
                }
            }

            let vp = Mat4 {
                m: [
                    pv.virtual_view_proj[0][0], pv.virtual_view_proj[0][1], pv.virtual_view_proj[0][2], pv.virtual_view_proj[0][3],
                    pv.virtual_view_proj[1][0], pv.virtual_view_proj[1][1], pv.virtual_view_proj[1][2], pv.virtual_view_proj[1][3],
                    pv.virtual_view_proj[2][0], pv.virtual_view_proj[2][1], pv.virtual_view_proj[2][2], pv.virtual_view_proj[2][3],
                    pv.virtual_view_proj[3][0], pv.virtual_view_proj[3][1], pv.virtual_view_proj[3][2], pv.virtual_view_proj[3][3],
                ],
            };
            let cp = pv.clip_plane;
            let mask_bounds = (mask_min_x, mask_max_x, mask_min_y, mask_max_y);

            for key in &self.portal_visible_keys {
                let Some(tris) = self.portal_mesh_cache.get(key) else {
                    continue;
                };
                raster_portal_triangles(
                    tris,
                    &vp,
                    cp,
                    mask_id,
                    mask_bounds,
                    width,
                    height,
                    &self.textures,
                    &self.portal_mask,
                    &mut self.color_buffer,
                    &mut self.depth_buffer,
                    fog_dist,
                    pv.dst_daylight,
                    fog_col,
                    self.brightness,
                );
            }

            if let Some(mob_tris) = self.portal_mob_tris.get(p_idx) {
                if !mob_tris.is_empty() {
                    raster_portal_triangles(
                        mob_tris,
                        &vp,
                        cp,
                        mask_id,
                        mask_bounds,
                        width,
                        height,
                        &self.textures,
                        &self.portal_mask,
                        &mut self.color_buffer,
                        &mut self.depth_buffer,
                        fog_dist,
                        pv.dst_daylight,
                        fog_col,
                        self.brightness,
                    );
                }
            }

            if self.portal_fx {
                apply_portal_jelly_filter(
                    &mut self.color_buffer,
                    &mut self.portal_fx_scratch,
                    &self.portal_mask,
                    mask_id,
                    mask_bounds,
                    width,
                    height,
                    self.total_time,
                    pv.dst_is_rether,
                );
            }
        }

        // DLACZEGO: Po wyrenderowaniu docelowego wymiaru przywracamy głębokość samego portalu w buforze głębi,
        // aby moby i gracze z bieżącego wymiaru znajdujący się ZA portalem nie prześwitywali przez niego.
        for idx in 0..total_px {
            if self.portal_mask[idx] != 0 {
                self.depth_buffer[idx] = self.portal_quad_depth[idx];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::math::IVec3;
    use crate::features::blocks::BlockId;
    use crate::features::world::WorldGeneratorType;

    #[test]
    fn close_portal_quad_is_pushed_past_near_plane() {
        let mut world = World::new_with_generator(7, WorldGeneratorType::Superflat);
        for x in 3..=6 {
            world.set_block(IVec3::new(x, 3, 4), BlockId::Obsidian);
            world.set_block(IVec3::new(x, 7, 4), BlockId::Obsidian);
        }
        for y in 4..=6 {
            world.set_block(IVec3::new(3, y, 4), BlockId::Obsidian);
            world.set_block(IVec3::new(6, y, 4), BlockId::Obsidian);
        }
        world.try_ignite_portal(IVec3::new(4, 4, 4)).unwrap();

        let renderer = Renderer::new(320, 180);
        let aspect = renderer.width as f32 / renderer.height as f32;

        let mut cam_pos_side = Camera::new(Vec3::new(5.0, 5.5, 4.48));
        cam_pos_side.yaw = std::f32::consts::FRAC_PI_2;
        let proj = cam_pos_side.projection_matrix(aspect);
        let vp = proj.mul(&cam_pos_side.view_matrix());
        let views = renderer.collect_portal_views(&world, &cam_pos_side, &proj, &vp);
        assert_eq!(views.len(), 1);
        for v in &views[0].quad_verts {
            assert!((*v - cam_pos_side.position).dot(Vec3::new(0.0, 0.0, 1.0)) >= 0.20);
        }

        let mut cam_neg_side = Camera::new(Vec3::new(5.0, 5.5, 4.52));
        cam_neg_side.yaw = -std::f32::consts::FRAC_PI_2;
        let vp_neg = proj.mul(&cam_neg_side.view_matrix());
        let views_neg = renderer.collect_portal_views(&world, &cam_neg_side, &proj, &vp_neg);
        assert_eq!(views_neg.len(), 1);
        for v in &views_neg[0].quad_verts {
            assert!((*v - cam_neg_side.position).dot(Vec3::new(0.0, 0.0, -1.0)) >= 0.20);
        }
    }

    #[test]
    fn portal_mob_tris_filter_dead_far_and_behind_clip_plane() {
        use crate::features::entities::mob::MobKind;

        let mut world = World::new_with_generator(7, WorldGeneratorType::Superflat);
        for x in 3..=6 {
            world.set_block(IVec3::new(x, 3, 4), BlockId::Obsidian);
            world.set_block(IVec3::new(x, 7, 4), BlockId::Obsidian);
        }
        for y in 4..=6 {
            world.set_block(IVec3::new(3, y, 4), BlockId::Obsidian);
            world.set_block(IVec3::new(6, y, 4), BlockId::Obsidian);
        }
        world.try_ignite_portal(IVec3::new(4, 4, 4)).unwrap();
        let dst = world.portals[0].rether;
        let dst_center = dst.center();

        let renderer = Renderer::new(160, 90);
        let aspect = renderer.width as f32 / renderer.height as f32;
        let mut cam = Camera::new(Vec3::new(5.0, 5.5, 7.5));
        cam.yaw = -std::f32::consts::FRAC_PI_2;
        let proj = cam.projection_matrix(aspect);
        let vp = proj.mul(&cam.view_matrix());
        let views = renderer.collect_portal_views(&world, &cam, &proj, &vp);
        assert_eq!(views.len(), 1);

        let cp = views[0].clip_plane;
        let inward = Vec3::new(cp[0], cp[1], cp[2]);
        let visible_mob = Mob::new(1, MobKind::Pig, dst_center + inward * 4.0);
        let mut dead_mob = Mob::new(2, MobKind::Pig, dst_center + inward * 3.0);
        dead_mob.is_dead = true;
        let behind_mob = Mob::new(3, MobKind::Pig, dst_center - inward * 5.0);
        let far_mob = Mob::new(4, MobKind::Pig, dst_center + inward * 60.0);

        let mut out = [Vec::new(), Vec::new()];
        populate_portal_mob_tris(&views, &[visible_mob.clone()], &mut out);
        let single_mob_tris = out[0].len();
        assert!(single_mob_tris > 0, "visible mob through portal must emit triangles");

        populate_portal_mob_tris(&views, &[dead_mob, behind_mob, far_mob], &mut out);
        assert!(
            out[0].is_empty(),
            "dead, behind-plane, and out-of-range mobs must be culled"
        );

        let many: Vec<Mob> = (0..40)
            .map(|i| Mob::new(i + 10, MobKind::Pig, dst_center + inward * (3.0 + i as f32 * 0.25)))
            .collect();
        populate_portal_mob_tris(&views, &many, &mut out);
        assert!(
            out[0].len() <= single_mob_tris * MAX_PORTAL_RENDER_MOBS + 128,
            "portal mob triangle emission should stay bounded by MAX_PORTAL_RENDER_MOBS"
        );
    }

    #[test]
    fn portal_renders_destination_players_and_blocks_same_dim_behind_quad() {
        let mut world = World::new_with_generator(7, WorldGeneratorType::Superflat);
        for x in 3..=6 {
            world.set_block(IVec3::new(x, 3, 4), BlockId::Obsidian);
            world.set_block(IVec3::new(x, 7, 4), BlockId::Obsidian);
        }
        for y in 4..=6 {
            world.set_block(IVec3::new(3, y, 4), BlockId::Obsidian);
            world.set_block(IVec3::new(6, y, 4), BlockId::Obsidian);
        }
        world.try_ignite_portal(IVec3::new(4, 4, 4)).unwrap();
        let dst_center = world.portals[0].rether.center();

        let renderer = Renderer::new(160, 90);
        let aspect = renderer.width as f32 / renderer.height as f32;
        let mut cam = Camera::new(Vec3::new(5.0, 5.5, 7.5));
        cam.yaw = -std::f32::consts::FRAC_PI_2;
        let proj = cam.projection_matrix(aspect);
        let vp = proj.mul(&cam.view_matrix());
        let views = renderer.collect_portal_views(&world, &cam, &proj, &vp);
        assert_eq!(views.len(), 1);

        let cp = views[0].clip_plane;
        let inward = Vec3::new(cp[0], cp[1], cp[2]);
        let make_rp = |id: u32, pos: Vec3, dim: u8, dead: bool| RemotePlayer {
            id,
            nickname: format!("P{id}"),
            pos,
            target_pos: pos,
            yaw: 0.0,
            target_yaw: 0.0,
            pitch: 0.0,
            target_pitch: 0.0,
            is_sneaking: false,
            is_sprinting: false,
            walk_phase: 0.0,
            hurt_timer: 0.0,
            dimension: dim,
            is_dead: dead,
            has_initial_pos: true,
            held_item: None,
            offhand_item: None,
            armor: [None; 4],
            health: 20.0,
            max_health: 20.0,
            eating_food: None,
            eating_fx_timer: 0.0,
        };

        let visible_rether = make_rp(1, dst_center + inward * 4.0, DimensionId::Rether.to_u8(), false);
        let same_dim = make_rp(2, dst_center + inward * 4.0, DimensionId::Overworld.to_u8(), false);
        let dead_rether = make_rp(3, dst_center + inward * 4.0, DimensionId::Rether.to_u8(), true);
        let behind_plane = make_rp(4, dst_center - inward * 4.0, DimensionId::Rether.to_u8(), false);

        let mut out = [Vec::new(), Vec::new()];
        populate_portal_player_tris(
            &views,
            &[&visible_rether, &same_dim, &dead_rether, &behind_plane],
            &mut out,
        );
        assert!(
            !out[0].is_empty(),
            "live destination-dimension player visible through portal must emit triangles"
        );

        let mut culled = [Vec::new(), Vec::new()];
        populate_portal_player_tris(&views, &[&same_dim, &dead_rether, &behind_plane], &mut culled);
        assert!(
            culled[0].is_empty(),
            "same-dimension, dead, or behind-plane players must not be rendered in portal view"
        );

        // Overworld player behind portal opening vs in front of portal opening
        let behind_portal = Vec3::new(5.0, 5.5, 2.5);
        let in_front = Vec3::new(5.0, 5.5, 6.0);
        let beside_portal = Vec3::new(10.0, 5.5, 2.5);
        assert!(is_segment_blocked_by_portal_views(cam.position, behind_portal, &views));
        assert!(!is_segment_blocked_by_portal_views(cam.position, in_front, &views));
        assert!(!is_segment_blocked_by_portal_views(cam.position, beside_portal, &views));

        // World portal raycast finds open RetherPortal block
        let hit_dist = world.raycast_portal_distance(cam.position, Vec3::new(0.0, 0.0, -1.0), 6.0);
        assert!(hit_dist.is_some());
    }

    #[test]
    fn portal_jelly_filter_distorts_masked_pixels_and_preserves_exterior() {
        let (w, h) = (64usize, 64usize);
        let exterior = 0x112233u32;
        let mut base_buf = vec![exterior; w * h];
        let mut mask = vec![0u8; w * h];

        for y in 16..48 {
            for x in 16..48 {
                let idx = y * w + x;
                mask[idx] = 1;
                base_buf[idx] = if ((x / 4) + (y / 4)) % 2 == 0 {
                    0xE03020
                } else {
                    0x20B0E0
                };
            }
        }

        let mut buf_t0 = base_buf.clone();
        let mut buf_t1 = base_buf.clone();
        let mut scratch = Vec::new();
        let bounds = (16, 47, 16, 47);

        apply_portal_jelly_filter(&mut buf_t0, &mut scratch, &mask, 1, bounds, w, h, 0.0, true);
        apply_portal_jelly_filter(&mut buf_t1, &mut scratch, &mask, 1, bounds, w, h, 1.3, true);

        let mut changed_from_base = 0usize;
        let mut changed_over_time = 0usize;
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if mask[idx] == 0 {
                    assert_eq!(buf_t0[idx], exterior, "exterior pixel must stay untouched");
                    assert_eq!(buf_t1[idx], exterior, "exterior pixel must stay untouched");
                } else {
                    if buf_t0[idx] != base_buf[idx] {
                        changed_from_base += 1;
                    }
                    if buf_t0[idx] != buf_t1[idx] {
                        changed_over_time += 1;
                    }
                }
            }
        }
        assert!(changed_from_base > 100, "jelly filter should visibly soften/distort portal pixels");
        assert!(changed_over_time > 100, "jelly wobble should animate across time");
    }
}
