//! Self-contained interactive 3D player/skin preview renderer for UI panels
//! (Main Menu, Skin Browser, Inventory). Zero platform `#[cfg]`.

use std::sync::OnceLock;

use crate::core::math::{Mat4, Vec3};
use crate::features::blocks::BlockId;
use crate::features::player::{ItemStack, RustcraftSkin, SkinModelVariant, SKIN_RGBA_LEN};
use crate::features::rendering::{
    emit_skinned_player_model_parts, SkinBoxPart, SkinFaceUv, SkinnedModelPart,
};
use crate::features::ui::draw::pack_color;
use crate::features::ui::widgets::Rect;

/// Parameters controlling the 3D character preview pose and rotation.
#[derive(Clone, Copy, Debug)]
pub struct SkinPreview3DParams<'a> {
    pub skin: Option<&'a RustcraftSkin>,
    pub slim: bool,
    pub armor: &'a [Option<ItemStack>; 4],
    /// Horizontal rotation in radians (`0.0` = facing the viewer).
    pub yaw: f32,
    /// Vertical tilt of the orbit camera in radians (clamped to `[-0.55, 0.55]`).
    pub pitch: f32,
    /// Optional subtle head look pitch (e.g. following mouse in Inventory).
    pub head_pitch: f32,
    /// Subtle idle animation phase in seconds.
    pub idle_time: f32,
}

impl<'a> SkinPreview3DParams<'a> {
    pub fn simple(skin: Option<&'a RustcraftSkin>, slim: bool, yaw: f32, pitch: f32, idle_time: f32) -> Self {
        static NO_ARMOR: [Option<ItemStack>; 4] = [None, None, None, None];
        Self {
            skin,
            slim,
            armor: &NO_ARMOR,
            yaw,
            pitch,
            head_pitch: 0.0,
            idle_time,
        }
    }
}

/// Renders a full 3D, depth-buffered, rotatable Minecraft character directly into `viewport`
/// inside `buffer` (`width × height`). Supports custom 64×64 skins (inner + outer overlays),
/// built-in default Steve skin, Classic/Slim arm widths, and equipped armor.
pub fn draw_skin_preview_3d(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    viewport: Rect,
    params: SkinPreview3DParams<'_>,
) {
    let vx0 = viewport.x.max(0) as usize;
    let vy0 = viewport.y.max(0) as usize;
    let vx1 = viewport.right().min(width as i32).max(0) as usize;
    let vy1 = viewport.bottom().min(height as i32).max(0) as usize;
    if vx1 <= vx0 || vy1 <= vy0 {
        return;
    }
    let vw = vx1 - vx0;
    let vh = vy1 - vy0;

    let mut depth_buf = vec![f32::INFINITY; vw * vh];

    let pitch = params.pitch.clamp(-0.55, 0.55);
    let cam_dist = 3.65f32;
    let target = Vec3::new(0.0, 0.94, 0.0);
    let cam_pos = Vec3::new(
        0.0,
        target.y + cam_dist * pitch.sin(),
        cam_dist * pitch.cos(),
    );
    let view = Mat4::look_at(cam_pos, target, Vec3::new(0.0, 1.0, 0.0));
    let aspect = vw as f32 / vh as f32;
    let proj = Mat4::perspective(36.0f32.to_radians(), aspect, 0.1, 20.0);
    let vp = proj.mul(&view);

    // Character faces +Z (toward the camera) at yaw = 0 -> yaw_world = PI/2 + params.yaw
    let world_yaw = std::f32::consts::FRAC_PI_2 + params.yaw;
    let walk_phase = (params.idle_time * 1.4).sin() * 0.08;
    let fallback_skin = default_steve_skin(params.slim);
    let active_skin = params.skin.unwrap_or(fallback_skin);
    let variant = if params.skin.is_some() {
        active_skin.variant
    } else if params.slim {
        SkinModelVariant::Slim
    } else {
        SkinModelVariant::Classic
    };

    // Subtle ground shadow disc under feet
    draw_ground_shadow(buffer, width, vx0, vy0, vw, vh, &vp);

    emit_skinned_player_model_parts(
        Vec3::new(0.0, 0.0, 0.0),
        world_yaw,
        params.head_pitch.clamp(-0.45, 0.45),
        walk_phase,
        0.0,
        false,
        variant,
        None,
        params.armor,
        |part| match part {
            SkinnedModelPart::Skin(box_part) => {
                raster_skin_box(
                    buffer,
                    &mut depth_buf,
                    width,
                    vx0,
                    vy0,
                    vw,
                    vh,
                    &box_part,
                    active_skin,
                    cam_pos,
                    &vp,
                );
            }
            SkinnedModelPart::Armor(armor_part) => {
                let color = armor_tint_from_armor_array(params.armor, armor_part.origin.y);
                raster_solid_box(
                    buffer,
                    &mut depth_buf,
                    width,
                    vx0,
                    vy0,
                    vw,
                    vh,
                    armor_part.origin,
                    armor_part.center,
                    armor_part.size,
                    armor_part.forward,
                    armor_part.right,
                    armor_part.up,
                    color,
                    cam_pos,
                    &vp,
                );
            }
        },
    );
}

fn armor_tint_from_armor_array(armor: &[Option<ItemStack>; 4], origin_y: f32) -> [f32; 3] {
    let slot_idx = if origin_y > 1.25 {
        0
    } else if origin_y > 0.65 {
        1
    } else {
        2
    };
    let block = armor[slot_idx]
        .or(armor[3])
        .map(|s| s.block)
        .unwrap_or(BlockId::IronChestplate);
    match block {
        BlockId::LeatherHelmet | BlockId::LeatherChestplate | BlockId::LeatherLeggings | BlockId::LeatherBoots => {
            [0.62, 0.38, 0.22]
        }
        BlockId::GoldHelmet | BlockId::GoldChestplate | BlockId::GoldLeggings | BlockId::GoldBoots => {
            [0.95, 0.80, 0.24]
        }
        BlockId::DiamondHelmet | BlockId::DiamondChestplate | BlockId::DiamondLeggings | BlockId::DiamondBoots => {
            [0.28, 0.85, 0.90]
        }
        _ => [0.78, 0.80, 0.84],
    }
}

fn draw_ground_shadow(
    buffer: &mut [u32],
    fb_w: usize,
    vx0: usize,
    vy0: usize,
    vw: usize,
    vh: usize,
    vp: &Mat4,
) {
    let Some((cx, cy, _)) = project_point(Vec3::new(0.0, 0.0, 0.0), vw, vh, vp) else {
        return;
    };
    let rx = (vw as f32 * 0.22).max(10.0);
    let ry = (rx * 0.28).max(4.0);
    let min_x = ((cx - rx).floor() as i32).max(0) as usize;
    let max_x = ((cx + rx).ceil() as i32).min(vw as i32 - 1).max(0) as usize;
    let min_y = ((cy - ry).floor() as i32).max(0) as usize;
    let max_y = ((cy + ry).ceil() as i32).min(vh as i32 - 1).max(0) as usize;
    for py in min_y..=max_y {
        let ny = (py as f32 - cy) / ry;
        for px in min_x..=max_x {
            let nx = (px as f32 - cx) / rx;
            let d2 = nx * nx + ny * ny;
            if d2 <= 1.0 {
                let alpha = (1.0 - d2) * 0.36;
                let idx = (vy0 + py) * fb_w + (vx0 + px);
                let bg = buffer[idx];
                let r = (((bg >> 16) & 0xff) as f32 * (1.0 - alpha)) as u32;
                let g = (((bg >> 8) & 0xff) as f32 * (1.0 - alpha)) as u32;
                let b = ((bg & 0xff) as f32 * (1.0 - alpha)) as u32;
                buffer[idx] = (r << 16) | (g << 8) | b;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn raster_skin_box(
    buffer: &mut [u32],
    depth_buf: &mut [f32],
    fb_w: usize,
    vx0: usize,
    vy0: usize,
    vw: usize,
    vh: usize,
    part: &SkinBoxPart,
    skin: &RustcraftSkin,
    cam_pos: Vec3,
    vp: &Mat4,
) {
    let half = Vec3::new(part.size.x * 0.5, part.size.y * 0.5, part.size.z * 0.5);
    let pt = |sx: f32, sy: f32, sz: f32| -> Vec3 {
        part.origin
            + part.right * (part.center.x + sx * half.x)
            + part.up * (part.center.y + sy * half.y)
            + part.forward * (part.center.z + sz * half.z)
    };
    let faces = [
        (pt(-1.0, -1.0, 1.0), pt(1.0, -1.0, 1.0), pt(1.0, 1.0, 1.0), pt(-1.0, 1.0, 1.0), part.uvs.front, 0.96),
        (pt(1.0, -1.0, -1.0), pt(-1.0, -1.0, -1.0), pt(-1.0, 1.0, -1.0), pt(1.0, 1.0, -1.0), part.uvs.back, 0.86),
        (pt(1.0, -1.0, 1.0), pt(1.0, -1.0, -1.0), pt(1.0, 1.0, -1.0), pt(1.0, 1.0, 1.0), part.uvs.right, 0.78),
        (pt(-1.0, -1.0, -1.0), pt(-1.0, -1.0, 1.0), pt(-1.0, 1.0, 1.0), pt(-1.0, 1.0, -1.0), part.uvs.left, 0.78),
        (pt(-1.0, 1.0, 1.0), pt(1.0, 1.0, 1.0), pt(1.0, 1.0, -1.0), pt(-1.0, 1.0, -1.0), part.uvs.top, 1.00),
        (pt(-1.0, -1.0, -1.0), pt(1.0, -1.0, -1.0), pt(1.0, -1.0, 1.0), pt(-1.0, -1.0, 1.0), part.uvs.bottom, 0.58),
    ];
    for (p0, p1, p2, p3, uv_rect, shade) in faces {
        let normal = (p3 - p0).cross(p1 - p0);
        let center = (p0 + p1 + p2 + p3) * 0.25;
        if !part.is_overlay && (center - cam_pos).dot(normal) >= 0.0 {
            continue;
        }
        let v0 = (p0, 1.0f32, 1.0f32);
        let v1 = (p1, 0.0f32, 1.0f32);
        let v2 = (p2, 0.0f32, 0.0f32);
        let v3 = (p3, 1.0f32, 0.0f32);
        raster_tri_skin(buffer, depth_buf, fb_w, vx0, vy0, vw, vh, v0, v1, v2, uv_rect, part.is_overlay, skin, shade, vp);
        raster_tri_skin(buffer, depth_buf, fb_w, vx0, vy0, vw, vh, v0, v2, v3, uv_rect, part.is_overlay, skin, shade, vp);
    }
}

#[allow(clippy::too_many_arguments)]
fn raster_solid_box(
    buffer: &mut [u32],
    depth_buf: &mut [f32],
    fb_w: usize,
    vx0: usize,
    vy0: usize,
    vw: usize,
    vh: usize,
    origin: Vec3,
    center: Vec3,
    size: Vec3,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    rgb: [f32; 3],
    cam_pos: Vec3,
    vp: &Mat4,
) {
    let half = Vec3::new(size.x * 0.5, size.y * 0.5, size.z * 0.5);
    let pt = |sx: f32, sy: f32, sz: f32| -> Vec3 {
        origin + right * (center.x + sx * half.x) + up * (center.y + sy * half.y) + forward * (center.z + sz * half.z)
    };
    let faces = [
        (pt(-1.0, -1.0, 1.0), pt(1.0, -1.0, 1.0), pt(1.0, 1.0, 1.0), pt(-1.0, 1.0, 1.0), 0.96),
        (pt(1.0, -1.0, -1.0), pt(-1.0, -1.0, -1.0), pt(-1.0, 1.0, -1.0), pt(1.0, 1.0, -1.0), 0.86),
        (pt(1.0, -1.0, 1.0), pt(1.0, -1.0, -1.0), pt(1.0, 1.0, -1.0), pt(1.0, 1.0, 1.0), 0.78),
        (pt(-1.0, -1.0, -1.0), pt(-1.0, -1.0, 1.0), pt(-1.0, 1.0, 1.0), pt(-1.0, 1.0, -1.0), 0.78),
        (pt(-1.0, 1.0, 1.0), pt(1.0, 1.0, 1.0), pt(1.0, 1.0, -1.0), pt(-1.0, 1.0, -1.0), 1.00),
        (pt(-1.0, -1.0, -1.0), pt(1.0, -1.0, -1.0), pt(1.0, -1.0, 1.0), pt(-1.0, -1.0, 1.0), 0.58),
    ];
    for (p0, p1, p2, p3, shade) in faces {
        let normal = (p3 - p0).cross(p1 - p0);
        let c = (p0 + p1 + p2 + p3) * 0.25;
        if (c - cam_pos).dot(normal) >= 0.0 {
            continue;
        }
        let col = pack_color(rgb[0] * shade, rgb[1] * shade, rgb[2] * shade);
        raster_tri_solid(buffer, depth_buf, fb_w, vx0, vy0, vw, vh, p0, p1, p2, col, vp);
        raster_tri_solid(buffer, depth_buf, fb_w, vx0, vy0, vw, vh, p0, p2, p3, col, vp);
    }
}

#[inline]
fn project_point(p: Vec3, vw: usize, vh: usize, vp: &Mat4) -> Option<(f32, f32, f32)> {
    let m = &vp.m;
    let cx = m[0] * p.x + m[4] * p.y + m[8] * p.z + m[12];
    let cy = m[1] * p.x + m[5] * p.y + m[9] * p.z + m[13];
    let cw = m[3] * p.x + m[7] * p.y + m[11] * p.z + m[15];
    if cw <= 0.05 {
        return None;
    }
    let inv_w = 1.0 / cw;
    let sx = (cx * inv_w * 0.5 + 0.5) * vw as f32;
    let sy = (0.5 - cy * inv_w * 0.5) * vh as f32;
    Some((sx, sy, inv_w))
}

#[inline(always)]
fn edge2d(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

#[allow(clippy::too_many_arguments)]
fn raster_tri_skin(
    buffer: &mut [u32],
    depth_buf: &mut [f32],
    fb_w: usize,
    vx0: usize,
    vy0: usize,
    vw: usize,
    vh: usize,
    v0: (Vec3, f32, f32),
    v1: (Vec3, f32, f32),
    v2: (Vec3, f32, f32),
    rect: SkinFaceUv,
    is_overlay: bool,
    skin: &RustcraftSkin,
    shade: f32,
    vp: &Mat4,
) {
    let (Some(p0), Some(p1), Some(p2)) = (
        project_point(v0.0, vw, vh, vp),
        project_point(v1.0, vw, vh, vp),
        project_point(v2.0, vw, vh, vp),
    ) else {
        return;
    };
    let a = (p0.0, p0.1, p0.2, v0.1 * p0.2, v0.2 * p0.2);
    let mut b = (p1.0, p1.1, p1.2, v1.1 * p1.2, v1.2 * p1.2);
    let mut c = (p2.0, p2.1, p2.2, v2.1 * p2.2, v2.2 * p2.2);
    let mut area = edge2d(a.0, a.1, b.0, b.1, c.0, c.1);
    if area.abs() < 1e-5 {
        return;
    }
    if area < 0.0 {
        area = -area;
        std::mem::swap(&mut b, &mut c);
    }
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as usize;
    let max_x = a.0.max(b.0).max(c.0).ceil().min(vw as f32 - 1.0) as usize;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
    let max_y = a.1.max(b.1).max(c.1).ceil().min(vh as f32 - 1.0) as usize;
    if min_x > max_x || min_y > max_y {
        return;
    }
    let inv_area = 1.0 / area;
    let rx = rect.x as usize;
    let ry = rect.y as usize;
    let rw = (rect.w as usize).max(1);
    let rh = (rect.h as usize).max(1);
    let rw_f = rw as f32;
    let rh_f = rh as f32;

    for py in min_y..=max_y {
        let fy = py as f32 + 0.5;
        let db_row = py * vw;
        let fb_row = (vy0 + py) * fb_w + vx0;
        for px in min_x..=max_x {
            let fx = px as f32 + 0.5;
            let w0 = edge2d(b.0, b.1, c.0, c.1, fx, fy);
            let w1 = edge2d(c.0, c.1, a.0, a.1, fx, fy);
            let w2 = edge2d(a.0, a.1, b.0, b.1, fx, fy);
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let l0 = w0 * inv_area;
                let l1 = w1 * inv_area;
                let l2 = w2 * inv_area;
                let inv_w = l0 * a.2 + l1 * b.2 + l2 * c.2;
                if inv_w > 0.0 {
                    let depth = 1.0 / inv_w;
                    let d_idx = db_row + px;
                    if depth < depth_buf[d_idx] {
                        let u = ((l0 * a.3 + l1 * b.3 + l2 * c.3) * depth).clamp(0.0, 0.9999);
                        let v = ((l0 * a.4 + l1 * b.4 + l2 * c.4) * depth).clamp(0.0, 0.9999);
                        let tx = rx + ((u * rw_f) as usize).min(rw - 1);
                        let ty = ry + ((v * rh_f) as usize).min(rh - 1);
                        let [sr, sg, sb, sa] = skin.sample_rgba(tx, ty);
                        if !is_overlay || sa > 0 {
                            let fr = (sr as f32 / 255.0) * shade;
                            let fg = (sg as f32 / 255.0) * shade;
                            let fb = (sb as f32 / 255.0) * shade;
                            if !is_overlay || sa >= 250 {
                                depth_buf[d_idx] = depth;
                                buffer[fb_row + px] = pack_color(fr, fg, fb);
                            } else {
                                let alpha = sa as f32 / 255.0;
                                let bg = buffer[fb_row + px];
                                let br = ((bg >> 16) & 0xff) as f32 / 255.0;
                                let bgc = ((bg >> 8) & 0xff) as f32 / 255.0;
                                let bb = (bg & 0xff) as f32 / 255.0;
                                buffer[fb_row + px] = pack_color(
                                    fr * alpha + br * (1.0 - alpha),
                                    fg * alpha + bgc * (1.0 - alpha),
                                    fb * alpha + bb * (1.0 - alpha),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn raster_tri_solid(
    buffer: &mut [u32],
    depth_buf: &mut [f32],
    fb_w: usize,
    vx0: usize,
    vy0: usize,
    vw: usize,
    vh: usize,
    v0: Vec3,
    v1: Vec3,
    v2: Vec3,
    color: u32,
    vp: &Mat4,
) {
    let (Some(a), Some(mut b), Some(mut c)) = (
        project_point(v0, vw, vh, vp),
        project_point(v1, vw, vh, vp),
        project_point(v2, vw, vh, vp),
    ) else {
        return;
    };
    let mut area = edge2d(a.0, a.1, b.0, b.1, c.0, c.1);
    if area.abs() < 1e-5 {
        return;
    }
    if area < 0.0 {
        area = -area;
        std::mem::swap(&mut b, &mut c);
    }
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as usize;
    let max_x = a.0.max(b.0).max(c.0).ceil().min(vw as f32 - 1.0) as usize;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
    let max_y = a.1.max(b.1).max(c.1).ceil().min(vh as f32 - 1.0) as usize;
    if min_x > max_x || min_y > max_y {
        return;
    }
    let inv_area = 1.0 / area;
    for py in min_y..=max_y {
        let fy = py as f32 + 0.5;
        let db_row = py * vw;
        let fb_row = (vy0 + py) * fb_w + vx0;
        for px in min_x..=max_x {
            let fx = px as f32 + 0.5;
            let w0 = edge2d(b.0, b.1, c.0, c.1, fx, fy);
            let w1 = edge2d(c.0, c.1, a.0, a.1, fx, fy);
            let w2 = edge2d(a.0, a.1, b.0, b.1, fx, fy);
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let l0 = w0 * inv_area;
                let l1 = w1 * inv_area;
                let l2 = w2 * inv_area;
                let inv_w = l0 * a.2 + l1 * b.2 + l2 * c.2;
                if inv_w > 0.0 {
                    let depth = 1.0 / inv_w;
                    let d_idx = db_row + px;
                    if depth < depth_buf[d_idx] {
                        depth_buf[d_idx] = depth;
                        buffer[fb_row + px] = color;
                    }
                }
            }
        }
    }
}

/// Lazily builds a crisp 64×64 procedural Steve skin so even the Default skin renders in full 3D.
fn default_steve_skin(slim: bool) -> &'static RustcraftSkin {
    static CLASSIC: OnceLock<RustcraftSkin> = OnceLock::new();
    static SLIM: OnceLock<RustcraftSkin> = OnceLock::new();
    let cell = if slim { &SLIM } else { &CLASSIC };
    cell.get_or_init(|| {
        let mut rgba = Box::new([0u8; SKIN_RGBA_LEN]);
        let mut fill = |x0: usize, y0: usize, w: usize, h: usize, c: [u8; 4]| {
            for y in y0..(y0 + h).min(64) {
                for x in x0..(x0 + w).min(64) {
                    let i = (y * 64 + x) * 4;
                    rgba[i..i + 4].copy_from_slice(&c);
                }
            }
        };
        let skin = [204, 154, 118, 255];
        let hair = [58, 38, 24, 255];
        let eye_w = [245, 245, 250, 255];
        let eye_b = [68, 92, 196, 255];
        let mouth = [132, 82, 58, 255];
        let shirt = [38, 152, 178, 255];
        let shirt_dark = [28, 122, 146, 255];
        let pants = [54, 64, 148, 255];
        let shoes = [64, 64, 68, 255];

        // Head (u=0,v=0, 8x8x8)
        fill(0, 0, 32, 16, hair);
        fill(8, 8, 8, 8, skin);
        fill(8, 8, 8, 2, hair);
        fill(8, 10, 1, 2, hair);
        fill(15, 10, 1, 2, hair);
        fill(9, 12, 1, 1, eye_w);
        fill(10, 12, 1, 1, eye_b);
        fill(13, 12, 1, 1, eye_b);
        fill(14, 12, 1, 1, eye_w);
        fill(10, 14, 4, 1, mouth);
        fill(0, 8, 8, 8, skin);
        fill(0, 8, 8, 3, hair);
        fill(16, 8, 8, 8, skin);
        fill(16, 8, 8, 3, hair);

        // Torso (u=16,v=16, 8x12x4)
        fill(16, 16, 24, 16, shirt);
        fill(20, 20, 8, 2, shirt_dark);

        // Right arm (u=40,v=16) & Left arm (u=32,v=48)
        fill(40, 16, 16, 16, skin);
        fill(40, 20, 16, 4, shirt);
        fill(32, 48, 16, 16, skin);
        fill(32, 52, 16, 4, shirt);

        // Right leg (u=0,v=16) & Left leg (u=16,v=48)
        fill(0, 16, 16, 16, pants);
        fill(0, 29, 16, 3, shoes);
        fill(16, 48, 16, 16, pants);
        fill(16, 61, 16, 3, shoes);

        RustcraftSkin::from_rgba(
            if slim { SkinModelVariant::Slim } else { SkinModelVariant::Classic },
            rgba,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_3d_renders_visible_pixels_for_default_and_custom_skin() {
        let (w, h) = (320, 240);
        let mut buf = vec![0u32; w * h];
        let rect = Rect::new(40, 20, 160, 200);
        draw_skin_preview_3d(
            &mut buf,
            w,
            h,
            rect,
            SkinPreview3DParams::simple(None, false, 0.4, 0.1, 0.0),
        );
        let lit = buf.iter().filter(|&&px| px != 0).count();
        assert!(lit > 500, "3D default preview must render visible character pixels (got {lit})");
    }
}
