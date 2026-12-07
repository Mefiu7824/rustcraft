//! Zero-allocation 64x64 player skin box rasterizer (used by both Software and WGPU overlay passes).
//! Samples `&RustcraftSkin` directly with alpha-cutout support for outer overlay layers; zero `#[cfg]`.

use crate::core::math::{Mat4, Vec3};
use crate::features::meshing::Vertex;
use crate::features::player::RustcraftSkin;
use crate::features::rendering::{compute_entity_light_rgb, SkinBoxPart, SkinFaceUv};

use super::clip::{clip_near_ao, edge, pack_color, project_to_screen_ao, to_clip_ao};
use super::types::Renderer;

impl Renderer {
    /// Rasterizes one oriented 64x64 skinned player cuboid (base layer or alpha-cutout overlay).
    pub(super) fn draw_skinned_oriented_box(
        &mut self,
        part: &SkinBoxPart,
        skin: &RustcraftSkin,
        hurt_tint: f32,
        camera_pos: Vec3,
        view_proj: &Mat4,
    ) {
        let half = Vec3::new(part.size.x * 0.5, part.size.y * 0.5, part.size.z * 0.5);
        let get_pt = |sx: f32, sy: f32, sz: f32| -> Vec3 {
            part.origin
                + part.right * (part.center.x + sx * half.x)
                + part.up * (part.center.y + sy * half.y)
                + part.forward * (part.center.z + sz * half.z)
        };

        let mut draw_quad = |p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, rect: SkinFaceUv, shade: f32| {
            let edge1 = p1 - p0;
            let edge2 = p3 - p0;
            let normal = edge2.cross(edge1);
            let center = (p0 + p1 + p2 + p3) * 0.25;
            // DLACZEGO: 3D overlay layers (hat, jacket, sleeves, pants) are rendered double-sided
            // like Minecraft so inner brims/collars remain visible through transparent pixels.
            if !part.is_overlay && (center - camera_pos).dot(normal) >= 0.0 {
                return;
            }

            // DLACZEGO: `draw_oriented_box` quad winding runs `p0 -> p1` right-to-left from an
            // external viewer's perspective (preserving CCW outward normal), so assigning `u=1`
            // on `p0/p3` and `u=0` on `p1/p2` displays asymmetric Minecraft skins un-mirrored.
            let (sky_light, block_light) = self.entity_light_override.unwrap_or((1.0, 0.0));
            let mut v0 = Vertex::new(p0, (1.0, 1.0), shade);
            let mut v1 = Vertex::new(p1, (0.0, 1.0), shade);
            let mut v2 = Vertex::new(p2, (0.0, 0.0), shade);
            let mut v3 = Vertex::new(p3, (1.0, 0.0), shade);
            for v in [&mut v0, &mut v1, &mut v2, &mut v3] {
                v.sky_light = sky_light;
                v.block_light = block_light;
            }

            self.raster_skin_triangle(v0, v1, v2, rect, part.is_overlay, skin, hurt_tint, view_proj);
            self.raster_skin_triangle(v0, v2, v3, rect, part.is_overlay, skin, hurt_tint, view_proj);
        };

        draw_quad(get_pt(-1.0, -1.0, 1.0), get_pt(1.0, -1.0, 1.0), get_pt(1.0, 1.0, 1.0), get_pt(-1.0, 1.0, 1.0), part.uvs.front, 0.85);
        draw_quad(get_pt(1.0, -1.0, -1.0), get_pt(-1.0, -1.0, -1.0), get_pt(-1.0, 1.0, -1.0), get_pt(1.0, 1.0, -1.0), part.uvs.back, 0.85);
        draw_quad(get_pt(1.0, -1.0, 1.0), get_pt(1.0, -1.0, -1.0), get_pt(1.0, 1.0, -1.0), get_pt(1.0, 1.0, 1.0), part.uvs.right, 0.70);
        draw_quad(get_pt(-1.0, -1.0, -1.0), get_pt(-1.0, -1.0, 1.0), get_pt(-1.0, 1.0, 1.0), get_pt(-1.0, 1.0, -1.0), part.uvs.left, 0.70);
        draw_quad(get_pt(-1.0, 1.0, 1.0), get_pt(1.0, 1.0, 1.0), get_pt(1.0, 1.0, -1.0), get_pt(-1.0, 1.0, -1.0), part.uvs.top, 1.00);
        draw_quad(get_pt(-1.0, -1.0, -1.0), get_pt(1.0, -1.0, -1.0), get_pt(1.0, -1.0, 1.0), get_pt(-1.0, -1.0, 1.0), part.uvs.bottom, 0.50);
    }

    #[allow(clippy::too_many_arguments)]
    fn raster_skin_triangle(
        &mut self,
        v0: Vertex,
        v1: Vertex,
        v2: Vertex,
        rect: SkinFaceUv,
        is_overlay: bool,
        skin: &RustcraftSkin,
        hurt_tint: f32,
        view_proj: &Mat4,
    ) {
        let c0 = to_clip_ao(v0, view_proj);
        let c1 = to_clip_ao(v1, view_proj);
        let c2 = to_clip_ao(v2, view_proj);

        let (clipped, clipped_len) = clip_near_ao(&[c0, c1, c2]);
        if clipped_len < 3 {
            return;
        }

        let width = self.width;
        let height = self.height;
        let fog_dist = if self.fog_enabled {
            (self.render_distance as f32 * 16.0).max(32.0)
        } else {
            0.0
        };
        let daylight = self.current_daylight;
        let fog_color = self.current_fog_color;
        let brightness = self.brightness;

        for i in 1..clipped_len - 1 {
            let a = project_to_screen_ao(&clipped[0], width, height);
            let b = project_to_screen_ao(&clipped[i], width, height);
            let c = project_to_screen_ao(&clipped[i + 1], width, height);

            // DLACZEGO: 3D backface culling already ran in `draw_skinned_oriented_box`;
            // screen-Y-down projection inverts winding for outward-facing quads, so flip
            // `(b, c)` when `area < 0` instead of culling every visible skin triangle.
            let mut area = edge(a.x, a.y, b.x, b.y, c.x, c.y);
            if area.abs() < 1e-6 {
                continue;
            }
            let (b, c) = if area < 0.0 {
                area = -area;
                (c, b)
            } else {
                (b, c)
            };

            let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as i32;
            let max_x = a.x.max(b.x).max(c.x).ceil().min(width as f32 - 1.0) as i32;
            let min_y = a.y.min(b.y).min(c.y).floor().max(0.0) as i32;
            let max_y = a.y.max(b.y).max(c.y).ceil().min(height as f32 - 1.0) as i32;
            if min_x > max_x || min_y > max_y {
                continue;
            }

            let inv_area = 1.0 / area;
            let dx0 = c.x - b.x;
            let dy0 = c.y - b.y;
            let dx1 = a.x - c.x;
            let dy1 = a.y - c.y;
            let dx2 = b.x - a.x;
            let dy2 = b.y - a.y;

            let fx0 = min_x as f32 + 0.5;
            let fy0 = min_y as f32 + 0.5;
            let mut w0_row = edge(b.x, b.y, c.x, c.y, fx0, fy0);
            let mut w1_row = edge(c.x, c.y, a.x, a.y, fx0, fy0);
            let mut w2_row = edge(a.x, a.y, b.x, b.y, fx0, fy0);

            let rx = rect.x as usize;
            let ry = rect.y as usize;
            let rw = (rect.w as usize).max(1);
            let rh = (rect.h as usize).max(1);
            let rw_f = rw as f32;
            let rh_f = rh as f32;

            for py in min_y..=max_y {
                let mut w0 = w0_row;
                let mut w1 = w1_row;
                let mut w2 = w2_row;
                let row_offset = (py as usize) * width;

                for px in min_x..=max_x {
                    if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                        let l0 = w0 * inv_area;
                        let l1 = w1 * inv_area;
                        let l2 = w2 * inv_area;
                        let inv_w = l0 * a.inv_w + l1 * b.inv_w + l2 * c.inv_w;
                        if inv_w > 0.0 {
                            let depth = 1.0 / inv_w;
                            let idx = row_offset + (px as usize);
                            if depth < self.depth_buffer[idx] {
                                let u = ((l0 * a.uv_over_w.0
                                    + l1 * b.uv_over_w.0
                                    + l2 * c.uv_over_w.0)
                                    * depth)
                                    .clamp(0.0, 0.9999);
                                let v = ((l0 * a.uv_over_w.1
                                    + l1 * b.uv_over_w.1
                                    + l2 * c.uv_over_w.1)
                                    * depth)
                                    .clamp(0.0, 0.9999);

                                let tx = rx + ((u * rw_f) as usize).min(rw - 1);
                                let ty = ry + ((v * rh_f) as usize).min(rh - 1);
                                let [sr, sg, sb, sa] = skin.sample_rgba(tx, ty);
                                if !is_overlay || sa > 0 {
                                    let ao = (l0 * a.ao_over_w
                                        + l1 * b.ao_over_w
                                        + l2 * c.ao_over_w)
                                        * depth;
                                    let sky = (l0 * a.sky_light_over_w
                                        + l1 * b.sky_light_over_w
                                        + l2 * c.sky_light_over_w)
                                        * depth;
                                    let block = (l0 * a.block_light_over_w
                                        + l1 * b.block_light_over_w
                                        + l2 * c.block_light_over_w)
                                        * depth;
                                    let [lr, lg, lb] =
                                        compute_entity_light_rgb(ao, sky, block, daylight, brightness);
                                    let mut r = (sr as f32 / 255.0) * lr;
                                    let mut g = (sg as f32 / 255.0) * lg;
                                    let mut bl = (sb as f32 / 255.0) * lb;
                                    if hurt_tint > 0.0 {
                                        r = r * (1.0 - hurt_tint) + 0.95 * hurt_tint;
                                        g = g * (1.0 - hurt_tint) + 0.12 * hurt_tint;
                                        bl = bl * (1.0 - hurt_tint) + 0.12 * hurt_tint;
                                    }
                                    let fog_t = if fog_dist > 0.0 {
                                        ((depth - fog_dist * 0.45) / (fog_dist * 0.55))
                                            .clamp(0.0, 1.0)
                                    } else {
                                        0.0
                                    };
                                    let fr = r * (1.0 - fog_t) + fog_color[0] * fog_t;
                                    let fg = g * (1.0 - fog_t) + fog_color[1] * fog_t;
                                    let fb = bl * (1.0 - fog_t) + fog_color[2] * fog_t;
                                    if !is_overlay || sa >= 250 {
                                        self.depth_buffer[idx] = depth;
                                        self.color_buffer[idx] = pack_color(fr, fg, fb);
                                    } else {
                                        let alpha = sa as f32 / 255.0;
                                        let bg = self.color_buffer[idx];
                                        let br = ((bg >> 16) & 0xff) as f32 / 255.0;
                                        let bgc = ((bg >> 8) & 0xff) as f32 / 255.0;
                                        let bb = (bg & 0xff) as f32 / 255.0;
                                        self.color_buffer[idx] = pack_color(
                                            fr * alpha + br * (1.0 - alpha),
                                            fg * alpha + bgc * (1.0 - alpha),
                                            fb * alpha + bb * (1.0 - alpha),
                                        );
                                    }
                                }
                            }
                        }
                    }

                    w0 += dy0;
                    w1 += dy1;
                    w2 += dy2;
                }

                w0_row -= dx0;
                w1_row -= dx1;
                w2_row -= dx2;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::player::{SkinModelVariant, SKIN_RGBA_LEN};
    use crate::graphics::camera::Camera;

    #[test]
    fn custom_skin_renders_visible_pixels_in_third_person_back_and_front() {
        let skin = RustcraftSkin::from_rgba(
            SkinModelVariant::Classic,
            Box::new([220u8; SKIN_RGBA_LEN]),
        );
        for (cam_pos, cam_yaw) in [
            (Vec3::new(0.0, 1.5, 3.5), -std::f32::consts::FRAC_PI_2),
            (Vec3::new(0.0, 1.5, -3.5), std::f32::consts::FRAC_PI_2),
        ] {
            let mut r = Renderer::new(160, 120);
            r.color_buffer.fill(0);
            r.depth_buffer.fill(f32::INFINITY);
            let mut cam = Camera::new(cam_pos);
            cam.yaw = cam_yaw;
            cam.pitch = 0.0;
            let vp = cam.projection_matrix(160.0 / 120.0).mul(&cam.view_matrix());
            r.draw_player_model_with_skin(
                Vec3::new(0.0, 0.0, 0.0),
                -std::f32::consts::FRAC_PI_2,
                0.0,
                0.0,
                0.0,
                false,
                0.0,
                None,
                None,
                &[None, None, None, None],
                Some(&skin),
                &cam,
                &vp,
            );
            let lit_pixels = r.color_buffer.iter().filter(|&&px| px != 0).count();
            assert!(
                lit_pixels > 100,
                "custom skin must render visible pixels in third-person (got {lit_pixels})"
            );

            // Also verify default (atlas-textured) player model is visible under F5
            r.color_buffer.fill(0);
            r.depth_buffer.fill(f32::INFINITY);
            r.draw_player_model_with_skin(
                Vec3::new(0.0, 0.0, 0.0),
                -std::f32::consts::FRAC_PI_2,
                0.0,
                0.0,
                0.0,
                false,
                0.0,
                None,
                None,
                &[None, None, None, None],
                None,
                &cam,
                &vp,
            );
            let default_lit = r.color_buffer.iter().filter(|&&px| px != 0).count();
            assert!(
                default_lit > 100,
                "default skin must render visible pixels in third-person (got {default_lit})"
            );
        }
    }
}
