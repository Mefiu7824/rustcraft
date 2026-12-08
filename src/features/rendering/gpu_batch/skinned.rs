//! Platform-agnostic 64x64 custom player skin, 2nd-layer overlay, and alpha-cutout armor GPU emitters.
//! Zero platform `#[cfg]`; shared by desktop WGPU direct surface and WASM WebGL2 renderers.

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::entities::ArrowEntity;
use crate::features::player::{Camera, ItemStack, SkinModelVariant, SKIN_HEIGHT, SKIN_WIDTH};
use crate::features::rendering::{
    compute_entity_light_rgb, compute_offhand_held_pose, emit_armor_overlay_parts,
    emit_player_model_parts, emit_skinned_player_model_parts, ArmorMaterial, SkinBoxPart,
    SkinFaceUv, SkinnedModelPart,
};

use super::entities::{entity_lit_color_with_light, hurt_tint_bytes, push_billboard};
use super::models::{append_item_3d_oriented_lit, append_oriented_box_lit};
use super::EntityQuadSink;

/// Tag bit indicating an opaque base-layer quad sampled from the 64x64 `skin_textures` `D2Array`.
pub const SKIN_OPAQUE_TAG_BIT: u32 = 0x4000_0000;
/// Tag bit indicating an alpha-cutout overlay/armor quad sampled from the 64x64 `skin_textures` `D2Array`.
pub const SKIN_OVERLAY_TAG_BIT: u32 = 0x8000_0000;
/// Reserved layers `0..4` in `skin_textures` for `[Leather, Iron, Gold, Diamond]` 64x64 armor sheets.
pub const ARMOR_SHEET_LAYERS: u32 = 4;

/// Maps an [`ArmorMaterial`] to its preloaded layer index (`0..=3`) inside `skin_textures`.
#[inline(always)]
pub const fn armor_material_layer(mat: ArmorMaterial) -> u32 {
    match mat {
        ArmorMaterial::Leather => 0,
        ArmorMaterial::Iron => 1,
        ArmorMaterial::Gold => 2,
        ArmorMaterial::Diamond => 3,
    }
}

#[inline]
fn skin_face_uvs(rect: SkinFaceUv) -> [(f32, f32); 4] {
    let inv_w = 1.0 / (SKIN_WIDTH as f32);
    let inv_h = 1.0 / (SKIN_HEIGHT as f32);
    let eps_u = 1e-4_f32;
    let eps_v = 1e-4_f32;
    let u0 = (rect.x as f32) * inv_w + eps_u;
    let v0 = (rect.y as f32) * inv_h + eps_v;
    let u1 = ((rect.x + rect.w) as f32) * inv_w - eps_u;
    let v1 = ((rect.y + rect.h) as f32) * inv_h - eps_v;
    // DLACZEGO: Matches `skin_raster.rs` (`u=1` on p0/p3, `u=0` on p1/p2) so asymmetric skins are un-mirrored.
    [(u1, v1), (u0, v1), (u0, v0), (u1, v0)]
}

/// Emits one oriented 64x64 skin or armor cuboid into `batch`.
#[allow(clippy::too_many_arguments)]
pub fn append_skin_box_lit(
    batch: &mut impl EntityQuadSink,
    part: &SkinBoxPart,
    skin_layer: u32,
    hurt_tint: f32,
    camera_pos: Vec3,
    daylight: f32,
    brightness: f32,
    entity_light: (f32, f32),
) {
    let half = Vec3::new(part.size.x * 0.5, part.size.y * 0.5, part.size.z * 0.5);
    let tint = hurt_tint_bytes(hurt_tint);
    let tag_bit = if part.is_overlay {
        SKIN_OVERLAY_TAG_BIT
    } else {
        SKIN_OPAQUE_TAG_BIT
    };
    let tagged_layer = skin_layer | tag_bit;

    let get_pt = |sx: f32, sy: f32, sz: f32| -> Vec3 {
        part.origin
            + part.right * (part.center.x + sx * half.x)
            + part.up * (part.center.y + sy * half.y)
            + part.forward * (part.center.z + sz * half.z)
    };

    let faces = [
        (get_pt(-1.0, -1.0, 1.0), get_pt(1.0, -1.0, 1.0), get_pt(1.0, 1.0, 1.0), get_pt(-1.0, 1.0, 1.0), part.uvs.front, 0.85),
        (get_pt(1.0, -1.0, -1.0), get_pt(-1.0, -1.0, -1.0), get_pt(-1.0, 1.0, -1.0), get_pt(1.0, 1.0, -1.0), part.uvs.back, 0.85),
        (get_pt(1.0, -1.0, 1.0), get_pt(1.0, -1.0, -1.0), get_pt(1.0, 1.0, -1.0), get_pt(1.0, 1.0, 1.0), part.uvs.right, 0.70),
        (get_pt(-1.0, -1.0, -1.0), get_pt(-1.0, -1.0, 1.0), get_pt(-1.0, 1.0, 1.0), get_pt(-1.0, 1.0, -1.0), part.uvs.left, 0.70),
        (get_pt(-1.0, 1.0, 1.0), get_pt(1.0, 1.0, 1.0), get_pt(1.0, 1.0, -1.0), get_pt(-1.0, 1.0, -1.0), part.uvs.top, 1.00),
        (get_pt(-1.0, -1.0, -1.0), get_pt(1.0, -1.0, -1.0), get_pt(1.0, -1.0, 1.0), get_pt(-1.0, -1.0, 1.0), part.uvs.bottom, 0.50),
    ];

    for (p0, p1, p2, p3, rect, shade) in faces {
        if !part.is_overlay {
            let normal = (p3 - p0).cross(p1 - p0);
            let center = (p0 + p1 + p2 + p3) * 0.25;
            if (center - camera_pos).dot(normal) >= 0.0 {
                continue;
            }
        }
        let color = entity_lit_color_with_light(
            shade,
            entity_light.0,
            entity_light.1,
            daylight,
            brightness,
        );
        batch.push_skin_quad(p0, p1, p2, p3, skin_face_uvs(rect), tagged_layer, color, tint);
    }
}

/// Emits an articulated player/NPC model with optional 64x64 custom skin, alpha-cutout armor, and main/offhand items.
#[allow(clippy::too_many_arguments)]
pub fn append_player_with_skin_lit(
    batch: &mut impl EntityQuadSink,
    feet_pos: Vec3,
    yaw: f32,
    pitch: f32,
    walk_phase: f32,
    swing_progress: f32,
    is_sneaking: bool,
    hurt_tint: f32,
    held_block: Option<BlockId>,
    offhand_block: Option<BlockId>,
    armor: &[Option<ItemStack>; 4],
    skin: Option<(u32, SkinModelVariant)>,
    camera_pos: Vec3,
    daylight: f32,
    brightness: f32,
    entity_light: (f32, f32),
) {
    let held_pose = if let Some((skin_layer, variant)) = skin {
        emit_skinned_player_model_parts(
            feet_pos,
            yaw,
            pitch,
            walk_phase,
            swing_progress,
            is_sneaking,
            variant,
            held_block,
            armor,
            |part| match part {
                SkinnedModelPart::Skin(box_part) => {
                    append_skin_box_lit(
                        batch,
                        &box_part,
                        skin_layer,
                        hurt_tint,
                        camera_pos,
                        daylight,
                        brightness,
                        entity_light,
                    );
                }
                SkinnedModelPart::Armor(armor_box) => {
                    append_skin_box_lit(
                        batch,
                        &armor_box.box_part,
                        armor_material_layer(armor_box.material),
                        hurt_tint,
                        camera_pos,
                        daylight,
                        brightness,
                        entity_light,
                    );
                }
            },
        )
    } else {
        let held = emit_player_model_parts(
            feet_pos,
            yaw,
            pitch,
            walk_phase,
            swing_progress,
            is_sneaking,
            held_block,
            &[None, None, None, None],
            |part| {
                append_oriented_box_lit(
                    batch,
                    &part,
                    hurt_tint,
                    camera_pos,
                    daylight,
                    brightness,
                    entity_light,
                )
            },
        );
        if armor.iter().any(|s| s.is_some()) {
            emit_armor_overlay_parts(
                feet_pos,
                yaw,
                pitch,
                walk_phase,
                swing_progress,
                is_sneaking,
                SkinModelVariant::Classic,
                armor,
                |armor_box| {
                    append_skin_box_lit(
                        batch,
                        &armor_box.box_part,
                        armor_material_layer(armor_box.material),
                        hurt_tint,
                        camera_pos,
                        daylight,
                        brightness,
                        entity_light,
                    );
                },
            );
        }
        held
    };

    if let Some(held) = held_pose {
        append_item_3d_oriented_lit(
            batch,
            held.block,
            held.pos,
            held.right,
            held.up,
            held.forward,
            0.85,
            daylight,
            brightness,
            entity_light,
        );
    }
    if let Some(off) = compute_offhand_held_pose(
        feet_pos,
        yaw,
        walk_phase,
        is_sneaking,
        offhand_block,
    ) {
        append_item_3d_oriented_lit(
            batch,
            off.block,
            off.pos,
            off.right,
            off.up,
            off.forward,
            0.75,
            daylight,
            brightness,
            entity_light,
        );
    }
}

/// Emits one in-flight arrow with sampled `(sky_light, block_light)` matching `render_scene.rs`.
pub fn append_arrow_lit(
    batch: &mut impl EntityQuadSink,
    arrow: &ArrowEntity,
    camera: &Camera,
    daylight: f32,
    brightness: f32,
    entity_light: Option<(f32, f32)>,
) {
    let [lr, lg, lb] = match entity_light {
        Some((sky, block)) => compute_entity_light_rgb(1.0, sky, block, daylight, brightness),
        None => [1.0, 1.0, 1.0],
    };
    let dir = if arrow.velocity.length() > 0.001 {
        arrow.velocity.normalized()
    } else {
        Vec3::new(0.0, -1.0, 0.0)
    };
    let right = camera.right_flat();
    let up = camera.up();
    push_billboard(
        batch,
        arrow.position,
        0.12,
        [0.35 * lr, 0.35 * lg, 0.38 * lb],
        right,
        up,
    );
    push_billboard(
        batch,
        arrow.position - dir * 0.18,
        0.09,
        [0.65 * lr, 0.45 * lg, 0.25 * lb],
        right,
        up,
    );
    push_billboard(
        batch,
        arrow.position - dir * 0.36,
        0.11,
        [0.95 * lr, 0.95 * lg, 0.95 * lb],
        right,
        up,
    );
}
