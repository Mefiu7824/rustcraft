//! 3D GPU geometry emitters for clouds, particles, bobber, arrows, cracks, items, mobs, TNT, and chest lids.

use crate::core::math::{IVec3, Vec3};
use crate::features::rendering::{compute_entity_light_rgb, DEFAULT_ENTITY_LIGHT};
use crate::gameplay::item::ItemEntity;
use crate::gameplay::mob::{Mob, MobKind};
use crate::graphics::atlas::TextureId;
use crate::graphics::camera::Camera;
use crate::world::World;

use super::models::{append_item_3d_oriented_lit};
use super::EntityQuadSink;

#[inline(always)]
pub fn entity_lit_color_with_light(
    shade: f32,
    sky_light: f32,
    block_light: f32,
    daylight: f32,
    brightness: f32,
) -> [f32; 4] {
    let [r, g, b] = compute_entity_light_rgb(shade, sky_light, block_light, daylight, brightness);
    [r, g, b, 1.0]
}

#[inline(always)]
pub fn entity_lit_color(shade: f32, daylight: f32, brightness: f32) -> [f32; 4] {
    entity_lit_color_with_light(shade, DEFAULT_ENTITY_LIGHT.0, DEFAULT_ENTITY_LIGHT.1, daylight, brightness)
}

#[inline(always)]
pub fn hurt_tint_bytes(hurt_tint: f32) -> [u8; 4] {
    [242, 31, 31, (hurt_tint.clamp(0.0, 1.0) * 255.0).round() as u8]
}

#[inline]
pub fn push_billboard(
    batch: &mut impl EntityQuadSink,
    pos: Vec3,
    size: f32,
    rgb: [f32; 3],
    right_flat: Vec3,
    up: Vec3,
) {
    let h = size * 0.5;
    let p0 = pos - right_flat * h - up * h;
    let p1 = pos + right_flat * h - up * h;
    let p2 = pos + right_flat * h + up * h;
    let p3 = pos - right_flat * h + up * h;
    batch.push_untextured_quad(p0, p1, p2, p3, [rgb[0], rgb[1], rgb[2], 1.0]);
}

pub fn append_clouds(
    batch: &mut impl EntityQuadSink,
    player_pos: Vec3,
    time: f32,
    daylight: f32,
    fog_col: [f32; 3],
    rain_strength: f32,
    thunder_strength: f32,
) {
    use crate::graphics::clouds::*;

    if (player_pos.y - CLOUD_Y).abs() > CLOUD_MAX_VERTICAL_DISTANCE {
        return;
    }

    let cloud_base = compute_cloud_color(daylight, fog_col, rain_strength, thunder_strength);
    let scroll = time * CLOUD_SCROLL_SPEED;
    let max_dist_sq = (7.5 * CLOUD_CELL_SIZE).powi(2);
    let (cx, cz) = cloud_origin_cell(player_pos, time);

    for dz in -7..=7 {
        for dx in -7..=7 {
            let gx = cx + dx;
            let gz = cz + dz;
            let center_x = (gx as f32 + 0.5) * CLOUD_CELL_SIZE + scroll;
            let center_z = (gz as f32 + 0.5) * CLOUD_CELL_SIZE;
            let dist_sq = (center_x - player_pos.x).powi(2) + (center_z - player_pos.z).powi(2);
            if dist_sq > max_dist_sq {
                continue;
            }
            emit_cloud_faces(gx, gz, player_pos, time, |p0, p1, p2, p3, shade| {
                let color = [
                    (cloud_base[0] * shade).clamp(0.0, 1.0),
                    (cloud_base[1] * shade).clamp(0.0, 1.0),
                    (cloud_base[2] * shade).clamp(0.0, 1.0),
                    0.80,
                ];
                batch.push_untextured_quad(p0, p1, p2, p3, color);
            });
        }
    }
}

pub fn append_particles(
    batch: &mut impl EntityQuadSink,
    particles: &[crate::gameplay::particles::Particle],
    camera: &Camera,
) {
    let right_flat = camera.right_flat();
    let up = Vec3::new(0.0, 1.0, 0.0);
    for p in particles {
        push_billboard(batch, p.pos, p.size, p.color, right_flat, up);
    }
}

pub fn append_fishing_bobber(
    batch: &mut impl EntityQuadSink,
    bobber: &crate::app::FishingBobber,
    camera: &Camera,
) {
    let right_flat = camera.right_flat();
    let up = Vec3::new(0.0, 1.0, 0.0);
    let bob_color = if bobber.in_water && bobber.bite_timer <= 0.0 {
        [1.0, 0.3, 0.1]
    } else {
        [0.9, 0.15, 0.15]
    };
    push_billboard(batch, bobber.pos, 0.16, bob_color, right_flat, up);
    push_billboard(
        batch,
        bobber.pos + Vec3::new(0.0, 0.08, 0.0),
        0.10,
        [0.95, 0.95, 0.95],
        right_flat,
        up,
    );
}

pub fn append_arrows(
    batch: &mut impl EntityQuadSink,
    arrows: &[crate::features::entities::ArrowEntity],
    camera: &Camera,
) {
    let right_flat = camera.right_flat();
    let up = Vec3::new(0.0, 1.0, 0.0);
    for arrow in arrows {
        let dir = if arrow.velocity.length() > 0.001 {
            arrow.velocity.normalized()
        } else {
            Vec3::new(0.0, -1.0, 0.0)
        };
        push_billboard(batch, arrow.position, 0.12, [0.35, 0.35, 0.38], right_flat, up);
        push_billboard(
            batch,
            arrow.position - dir * 0.18,
            0.09,
            [0.65, 0.45, 0.25],
            right_flat,
            up,
        );
        push_billboard(
            batch,
            arrow.position - dir * 0.36,
            0.11,
            [0.95, 0.95, 0.95],
            right_flat,
            up,
        );
    }
}

pub fn append_block_break_cracks(
    batch: &mut impl EntityQuadSink,
    target: IVec3,
    progress: f32,
    daylight: f32,
    brightness: f32,
) {
    let min = Vec3::new(target.x as f32, target.y as f32, target.z as f32);
    let max = Vec3::new(target.x as f32 + 1.0, target.y as f32 + 1.0, target.z as f32 + 1.0);
    append_block_break_cracks_bounds(batch, min, max, progress, daylight, brightness);
}

pub fn append_block_break_cracks_bounds(
    batch: &mut impl EntityQuadSink,
    min: Vec3,
    max: Vec3,
    progress: f32,
    daylight: f32,
    brightness: f32,
) {
    if progress <= 0.0 {
        return;
    }
    let stage = ((progress * 10.0).floor() as usize).min(9);
    let crack_tex = TextureId::destroy_stage(stage);
    let color = entity_lit_color(1.0, daylight, brightness);
    let eps = 0.003f32;
    let x0 = min.x - eps;
    let x1 = max.x + eps;
    let y0 = min.y - eps;
    let y1 = max.y + eps;
    let z0 = min.z - eps;
    let z1 = max.z + eps;

    let faces = [
        (Vec3::new(x0, y1, z1), Vec3::new(x1, y1, z1), Vec3::new(x1, y1, z0), Vec3::new(x0, y1, z0)),
        (Vec3::new(x0, y0, z0), Vec3::new(x1, y0, z0), Vec3::new(x1, y0, z1), Vec3::new(x0, y0, z1)),
        (Vec3::new(x0, y0, z1), Vec3::new(x1, y0, z1), Vec3::new(x1, y1, z1), Vec3::new(x0, y1, z1)),
        (Vec3::new(x1, y0, z0), Vec3::new(x0, y0, z0), Vec3::new(x0, y1, z0), Vec3::new(x1, y1, z0)),
        (Vec3::new(x0, y0, z0), Vec3::new(x0, y0, z1), Vec3::new(x0, y1, z1), Vec3::new(x0, y1, z0)),
        (Vec3::new(x1, y0, z1), Vec3::new(x1, y0, z0), Vec3::new(x1, y1, z0), Vec3::new(x1, y1, z1)),
    ];
    for (c0, c1, c2, c3) in faces {
        batch.push_textured_quad(c0, c1, c2, c3, crack_tex, color, [0; 4]);
    }
}

pub fn append_item_shadow(
    batch: &mut impl EntityQuadSink,
    item: &ItemEntity,
    world: &World,
    daylight: f32,
    brightness: f32,
) {
    let ipos_x = item.position.x.floor() as i32;
    let ipos_z = item.position.z.floor() as i32;
    let item_y = item.position.y;
    for dy in 0..=3 {
        let test_y = (item_y.floor() as i32) - dy;
        let b = world.get_block(IVec3::new(ipos_x, test_y, ipos_z));
        if b.is_solid() {
            let top_y = test_y as f32 + 1.0 + 0.015;
            if item_y >= top_y - 0.2 {
                let s_rad = 0.22f32;
                let s_c0 = Vec3::new(item.position.x - s_rad, top_y, item.position.z + s_rad);
                let s_c1 = Vec3::new(item.position.x + s_rad, top_y, item.position.z + s_rad);
                let s_c2 = Vec3::new(item.position.x + s_rad, top_y, item.position.z - s_rad);
                let s_c3 = Vec3::new(item.position.x - s_rad, top_y, item.position.z - s_rad);
                let color = entity_lit_color(1.0, daylight, brightness);
                batch.push_textured_quad(s_c0, s_c1, s_c2, s_c3, TextureId::EntityShadow, color, [0; 4]);
                break;
            }
        }
    }
}

pub fn append_dropped_item_3d_lit(
    batch: &mut impl EntityQuadSink,
    item: &ItemEntity,
    daylight: f32,
    brightness: f32,
    entity_light: (f32, f32),
) {
    let y_offset = (item.age * 3.0).sin() * 0.08;
    let mut pos = item.position;
    pos.y += y_offset;
    let yaw = item.age * 2.5;
    let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
    let up = Vec3::new(0.0, 1.0, 0.0);
    let forward = Vec3::new(yaw.sin(), 0.0, yaw.cos());
    append_item_3d_oriented_lit(batch, item.block, pos, right, up, forward, 0.85, daylight, brightness, entity_light);
}

pub fn append_dropped_item_3d(
    batch: &mut impl EntityQuadSink,
    item: &ItemEntity,
    daylight: f32,
    brightness: f32,
) {
    append_dropped_item_3d_lit(batch, item, daylight, brightness, DEFAULT_ENTITY_LIGHT);
}

pub fn append_mob_lit(
    batch: &mut impl EntityQuadSink,
    mob: &Mob,
    camera_pos: Vec3,
    daylight: f32,
    brightness: f32,
    entity_light: (f32, f32),
) {
    let hurt_tint = if mob.hurt_timer > 0.0 {
        0.7
    } else if mob.kind == MobKind::Reaper && mob.fuse > 0.0 && ((mob.fuse * 9.0) as i32 % 2 == 1) {
        0.85
    } else {
        0.0
    };
    let tint = hurt_tint_bytes(hurt_tint);
    crate::gameplay::mob::emit_mob_boxes(mob, |b| {
        b.emit_visible_faces(camera_pos, |p0, p1, p2, p3, tex, shade| {
            let color = entity_lit_color_with_light(shade, entity_light.0, entity_light.1, daylight, brightness);
            batch.push_textured_quad(p0, p1, p2, p3, tex, color, tint);
        });
    });
}

pub fn append_mob(
    batch: &mut impl EntityQuadSink,
    mob: &Mob,
    camera_pos: Vec3,
    daylight: f32,
    brightness: f32,
) {
    append_mob_lit(batch, mob, camera_pos, daylight, brightness, DEFAULT_ENTITY_LIGHT);
}

pub fn append_tnt_lit(
    batch: &mut impl EntityQuadSink,
    tnt: &crate::world::PrimedTnt,
    camera_pos: Vec3,
    daylight: f32,
    brightness: f32,
    entity_light: (f32, f32),
) {
    let p = tnt.pos;
    let (x0, x1) = (p.x, p.x + 1.0);
    let (y0, y1) = (p.y, p.y + 1.0);
    let (z0, z1) = (p.z, p.z + 1.0);
    let flash = (tnt.fuse * 12.0).sin().abs() * 0.6;
    let tint = [255, 255, 255, (flash.clamp(0.0, 1.0) * 255.0).round() as u8];

    let faces = [
        (Vec3::new(x0, y1, z1), Vec3::new(x1, y1, z1), Vec3::new(x1, y1, z0), Vec3::new(x0, y1, z0), TextureId::TntTop, 1.00),
        (Vec3::new(x0, y0, z0), Vec3::new(x1, y0, z0), Vec3::new(x1, y0, z1), Vec3::new(x0, y0, z1), TextureId::TntTop, 0.50),
        (Vec3::new(x0, y0, z1), Vec3::new(x1, y0, z1), Vec3::new(x1, y1, z1), Vec3::new(x0, y1, z1), TextureId::TntSide, 0.85),
        (Vec3::new(x1, y0, z0), Vec3::new(x0, y0, z0), Vec3::new(x0, y1, z0), Vec3::new(x1, y1, z0), TextureId::TntSide, 0.85),
        (Vec3::new(x0, y0, z0), Vec3::new(x0, y0, z1), Vec3::new(x0, y1, z1), Vec3::new(x0, y1, z0), TextureId::TntSide, 0.70),
        (Vec3::new(x1, y0, z1), Vec3::new(x1, y0, z0), Vec3::new(x1, y1, z0), Vec3::new(x1, y1, z1), TextureId::TntSide, 0.70),
    ];

    for (c0, c1, c2, c3, tex, ao) in faces {
        let normal = (c1 - c0).cross(c3 - c0);
        let center = (c0 + c1 + c2 + c3) * 0.25;
        if (center - camera_pos).dot(normal) >= 0.0 {
            continue;
        }
        let color = entity_lit_color_with_light(ao, entity_light.0, entity_light.1, daylight, brightness);
        batch.push_textured_quad(c0, c1, c2, c3, tex, color, tint);
    }
}

pub fn append_tnt(
    batch: &mut impl EntityQuadSink,
    tnt: &crate::world::PrimedTnt,
    camera_pos: Vec3,
    daylight: f32,
    brightness: f32,
) {
    append_tnt_lit(batch, tnt, camera_pos, daylight, brightness, DEFAULT_ENTITY_LIGHT);
}

#[allow(clippy::too_many_arguments)]
pub fn append_chest_lid(
    batch: &mut impl EntityQuadSink,
    pos: IVec3,
    facing_yaw: f32,
    lid_angle: f32,
    sky_light: f32,
    block_light: f32,
    camera_pos: Vec3,
    daylight: f32,
    brightness: f32,
) {
    crate::features::rendering::emit_chest_lid_boxes(pos, facing_yaw, lid_angle, |part| {
        part.emit_visible_faces(camera_pos, |p0, p1, p2, p3, tex, shade| {
            let [r, g, b] = compute_entity_light_rgb(shade, sky_light, block_light, daylight, brightness);
            batch.push_textured_quad(p0, p1, p2, p3, tex, [r, g, b, 1.0], [0; 4]);
        });
    });
}
