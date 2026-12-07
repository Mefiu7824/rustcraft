//! Minecraft 64x64 player skin UV mapping and articulated body/overlay box emitter.
//! Supports Classic (4px arm) and Slim (3px arm) variants plus skin overlays and per-piece armor.
//! Strictly platform-agnostic (zero `#[cfg]`).

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::player::{ItemStack, SkinModelVariant};

use super::armor_textures::{
    ArmorMaterial, BOOTS_UVS, CHEST_ARM_UVS, CHEST_TORSO_UVS, HELMET_UVS, LEGGINGS_LEG_UVS,
    LEGGINGS_WAIST_UVS,
};
use super::player_parts::PlayerHeldItemPose;

/// Pixel rectangle `(x, y, w, h)` on a normalized 64x64 `RustcraftSkin` sheet.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SkinFaceUv {
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
}

impl SkinFaceUv {
    #[inline]
    pub const fn new(x: u8, y: u8, w: u8, h: u8) -> Self {
        Self { x, y, w, h }
    }
}

/// Six-face UV rectangle set for a standard Minecraft cuboid laid out at `(u, v)` with `(w, h, d)`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SkinBoxUvs {
    pub top: SkinFaceUv,
    pub bottom: SkinFaceUv,
    pub front: SkinFaceUv,
    pub back: SkinFaceUv,
    pub left: SkinFaceUv,
    pub right: SkinFaceUv,
}

impl SkinBoxUvs {
    #[inline]
    pub const fn mc_box(u: u8, v: u8, w: u8, h: u8, d: u8) -> Self {
        Self {
            top: SkinFaceUv::new(u + d, v, w, d),
            bottom: SkinFaceUv::new(u + d + w, v, w, d),
            right: SkinFaceUv::new(u, v + d, d, h),
            front: SkinFaceUv::new(u + d, v + d, w, h),
            left: SkinFaceUv::new(u + d + w, v + d, d, h),
            back: SkinFaceUv::new(u + d + w + d, v + d, w, h),
        }
    }
}

/// Oriented box primitive sampled directly from a 64x64 `RustcraftSkin`.
#[derive(Copy, Clone, Debug)]
pub struct SkinBoxPart {
    pub origin: Vec3,
    pub center: Vec3,
    pub size: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub uvs: SkinBoxUvs,
    pub is_overlay: bool,
}

/// Per-piece alpha-cutout armor cuboid sampled from the material's 64x64 armor sheet.
#[derive(Copy, Clone, Debug)]
pub struct ArmorOverlayPart {
    pub material: ArmorMaterial,
    pub box_part: SkinBoxPart,
}

/// Either a 64x64 skinned body/overlay box or a per-piece alpha-cutout armor overlay box.
#[derive(Copy, Clone, Debug)]
pub enum SkinnedModelPart {
    Skin(SkinBoxPart),
    Armor(ArmorOverlayPart),
}

struct PlayerPoseRig {
    player_right: Vec3,
    arm_w_px: u8,
    arm_w_world: f32,
    sneak_y_drop: f32,
    sneak_forward: Vec3,
    head_origin: Vec3,
    head_forward: Vec3,
    head_up: Vec3,
    body_origin: Vec3,
    torso_center: Vec3,
    torso_forward: Vec3,
    torso_up: Vec3,
    left_shoulder_origin: Vec3,
    left_arm_forward: Vec3,
    left_arm_up: Vec3,
    right_shoulder_origin: Vec3,
    right_arm_forward: Vec3,
    right_arm_up: Vec3,
    left_hip_origin: Vec3,
    left_leg_forward: Vec3,
    left_leg_up: Vec3,
    right_hip_origin: Vec3,
    right_leg_forward: Vec3,
    right_leg_up: Vec3,
}

impl PlayerPoseRig {
    fn compute(
        pos: Vec3,
        yaw: f32,
        pitch: f32,
        walk_phase: f32,
        swing_progress: f32,
        is_sneaking: bool,
        variant: SkinModelVariant,
    ) -> Self {
        let player_forward = Vec3::new(yaw.cos(), 0.0, yaw.sin()).normalized();
        let player_right = Vec3::new(-yaw.sin(), 0.0, yaw.cos()).normalized();
        let player_up = Vec3::new(0.0, 1.0, 0.0);

        let leg_swing = walk_phase.sin() * 0.65;
        let sneak_y_drop: f32 = if is_sneaking { 0.22 } else { 0.0 };
        let sneak_torso_pitch: f32 = if is_sneaking { 0.28 } else { 0.0 };
        let sneak_forward = if is_sneaking {
            player_forward * 0.16
        } else {
            Vec3::zero()
        };

        let (arm_w_px, arm_w_world, shoulder_offset) = match variant {
            SkinModelVariant::Classic => (4u8, 0.24f32, 0.36f32),
            SkinModelVariant::Slim => (3u8, 0.18f32, 0.33f32),
        };

        let head_origin = pos + player_up * (1.44 - sneak_y_drop) + sneak_forward;
        let head_forward = (player_forward * pitch.cos() + player_up * pitch.sin()).normalized();
        let head_up = (player_up * pitch.cos() - player_forward * pitch.sin()).normalized();

        let body_origin = pos + player_up * 0.72;
        let torso_forward =
            (player_forward * sneak_torso_pitch.cos() - player_up * sneak_torso_pitch.sin())
                .normalized();
        let torso_up =
            (player_up * sneak_torso_pitch.cos() + player_forward * sneak_torso_pitch.sin())
                .normalized();
        let torso_center = Vec3::new(0.0, 0.36 - sneak_y_drop * 0.5, 0.0) + sneak_forward * 0.5;

        let left_shoulder_origin =
            pos - player_right * shoulder_offset + player_up * (1.44 - sneak_y_drop) + sneak_forward * 0.5;
        let left_arm_pitch = -leg_swing;
        let left_arm_forward =
            (player_forward * left_arm_pitch.cos() + player_up * left_arm_pitch.sin()).normalized();
        let left_arm_up =
            (player_up * left_arm_pitch.cos() - player_forward * left_arm_pitch.sin()).normalized();

        let arm_swing_angle = if swing_progress > 0.0 {
            let swing = (swing_progress * std::f32::consts::PI).sin() * 1.3;
            leg_swing * 0.3 + swing
        } else {
            leg_swing
        };
        let right_shoulder_origin =
            pos + player_right * shoulder_offset + player_up * (1.44 - sneak_y_drop) + sneak_forward * 0.5;
        let right_arm_forward =
            (player_forward * arm_swing_angle.cos() + player_up * arm_swing_angle.sin())
                .normalized();
        let right_arm_up =
            (player_up * arm_swing_angle.cos() - player_forward * arm_swing_angle.sin())
                .normalized();

        let left_hip_origin = pos - player_right * 0.12 + player_up * 0.72;
        let left_leg_pitch = leg_swing;
        let left_leg_forward =
            (player_forward * left_leg_pitch.cos() + player_up * left_leg_pitch.sin()).normalized();
        let left_leg_up =
            (player_up * left_leg_pitch.cos() - player_forward * left_leg_pitch.sin()).normalized();

        let right_hip_origin = pos + player_right * 0.12 + player_up * 0.72;
        let right_leg_pitch = -leg_swing;
        let right_leg_forward =
            (player_forward * right_leg_pitch.cos() + player_up * right_leg_pitch.sin())
                .normalized();
        let right_leg_up =
            (player_up * right_leg_pitch.cos() - player_forward * right_leg_pitch.sin())
                .normalized();

        Self {
            player_right,
            arm_w_px,
            arm_w_world,
            sneak_y_drop,
            sneak_forward,
            head_origin,
            head_forward,
            head_up,
            body_origin,
            torso_center,
            torso_forward,
            torso_up,
            left_shoulder_origin,
            left_arm_forward,
            left_arm_up,
            right_shoulder_origin,
            right_arm_forward,
            right_arm_up,
            left_hip_origin,
            left_leg_forward,
            left_leg_up,
            right_hip_origin,
            right_leg_forward,
            right_leg_up,
        }
    }
}

fn emit_armor_with_rig<F>(rig: &PlayerPoseRig, armor: &[Option<ItemStack>; 4], mut emit: F)
where
    F: FnMut(ArmorOverlayPart),
{
    if let Some(helmet) = &armor[0] {
        if let Some(material) = ArmorMaterial::from_block(helmet.block) {
            emit(ArmorOverlayPart {
                material,
                box_part: SkinBoxPart {
                    origin: rig.head_origin,
                    center: Vec3::new(0.0, 0.24, 0.0),
                    size: Vec3::new(0.57, 0.57, 0.57),
                    forward: rig.head_forward,
                    right: rig.player_right,
                    up: rig.head_up,
                    uvs: HELMET_UVS,
                    is_overlay: true,
                },
            });
        }
    }

    if let Some(chest) = &armor[1] {
        if let Some(material) = ArmorMaterial::from_block(chest.block) {
            emit(ArmorOverlayPart {
                material,
                box_part: SkinBoxPart {
                    origin: rig.body_origin,
                    center: rig.torso_center,
                    size: Vec3::new(0.55, 0.77, 0.31),
                    forward: rig.torso_forward,
                    right: rig.player_right,
                    up: rig.torso_up,
                    uvs: CHEST_TORSO_UVS,
                    is_overlay: true,
                },
            });
            for &(shoulder_origin, arm_forward, arm_up) in &[
                (rig.left_shoulder_origin, rig.left_arm_forward, rig.left_arm_up),
                (rig.right_shoulder_origin, rig.right_arm_forward, rig.right_arm_up),
            ] {
                emit(ArmorOverlayPart {
                    material,
                    box_part: SkinBoxPart {
                        origin: shoulder_origin,
                        center: Vec3::new(0.0, -0.36, 0.0),
                        size: Vec3::new(rig.arm_w_world + 0.06, 0.76, 0.30),
                        forward: arm_forward,
                        right: rig.player_right,
                        up: arm_up,
                        uvs: CHEST_ARM_UVS,
                        is_overlay: true,
                    },
                });
            }
        }
    }

    // DLACZEGO: Leggings sit inside the chestplate (0.53x0.29 vs 0.55x0.31) and inside
    // boots (0.29 vs 0.31) while staying strictly outside skin overlays (0.51x0.27 / 0.27).
    if let Some(legs) = &armor[2] {
        if let Some(material) = ArmorMaterial::from_block(legs.block) {
            emit(ArmorOverlayPart {
                material,
                box_part: SkinBoxPart {
                    origin: rig.body_origin,
                    center: Vec3::new(0.0, 0.12 - rig.sneak_y_drop * 0.5, 0.0)
                        + rig.sneak_forward * 0.5,
                    size: Vec3::new(0.53, 0.25, 0.29),
                    forward: rig.torso_forward,
                    right: rig.player_right,
                    up: rig.torso_up,
                    uvs: LEGGINGS_WAIST_UVS,
                    is_overlay: true,
                },
            });
            for &(hip_origin, leg_forward, leg_up) in &[
                (rig.left_hip_origin, rig.left_leg_forward, rig.left_leg_up),
                (rig.right_hip_origin, rig.right_leg_forward, rig.right_leg_up),
            ] {
                emit(ArmorOverlayPart {
                    material,
                    box_part: SkinBoxPart {
                        origin: hip_origin,
                        center: Vec3::new(0.0, -0.36, 0.0),
                        size: Vec3::new(0.29, 0.75, 0.29),
                        forward: leg_forward,
                        right: rig.player_right,
                        up: leg_up,
                        uvs: LEGGINGS_LEG_UVS,
                        is_overlay: true,
                    },
                });
            }
        }
    }

    if let Some(boots) = &armor[3] {
        if let Some(material) = ArmorMaterial::from_block(boots.block) {
            for &(hip_origin, leg_forward, leg_up) in &[
                (rig.left_hip_origin, rig.left_leg_forward, rig.left_leg_up),
                (rig.right_hip_origin, rig.right_leg_forward, rig.right_leg_up),
            ] {
                emit(ArmorOverlayPart {
                    material,
                    box_part: SkinBoxPart {
                        origin: hip_origin,
                        center: Vec3::new(0.0, -0.36, 0.0),
                        size: Vec3::new(0.31, 0.76, 0.31),
                        forward: leg_forward,
                        right: rig.player_right,
                        up: leg_up,
                        uvs: BOOTS_UVS,
                        is_overlay: true,
                    },
                });
            }
        }
    }
}

/// Emits only the per-piece alpha-cutout armor overlays for an articulated player pose.
#[allow(clippy::too_many_arguments)]
pub fn emit_armor_overlay_parts<F>(
    pos: Vec3,
    yaw: f32,
    pitch: f32,
    walk_phase: f32,
    swing_progress: f32,
    is_sneaking: bool,
    variant: SkinModelVariant,
    armor: &[Option<ItemStack>; 4],
    emit: F,
) where
    F: FnMut(ArmorOverlayPart),
{
    let rig = PlayerPoseRig::compute(pos, yaw, pitch, walk_phase, swing_progress, is_sneaking, variant);
    emit_armor_with_rig(&rig, armor, emit);
}

/// Emits articulated 64x64 skinned player limbs + second-layer overlays, plus equipped armor boxes.
#[allow(clippy::too_many_arguments)]
pub fn emit_skinned_player_model_parts<F>(
    pos: Vec3,
    yaw: f32,
    pitch: f32,
    walk_phase: f32,
    swing_progress: f32,
    is_sneaking: bool,
    variant: SkinModelVariant,
    held_block: Option<BlockId>,
    armor: &[Option<ItemStack>; 4],
    mut emit: F,
) -> Option<PlayerHeldItemPose>
where
    F: FnMut(SkinnedModelPart),
{
    let rig = PlayerPoseRig::compute(pos, yaw, pitch, walk_phase, swing_progress, is_sneaking, variant);

    // 1. Head + Hat overlay
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.head_origin,
        center: Vec3::new(0.0, 0.24, 0.0),
        size: Vec3::new(0.48, 0.48, 0.48),
        forward: rig.head_forward,
        right: rig.player_right,
        up: rig.head_up,
        uvs: SkinBoxUvs::mc_box(0, 0, 8, 8, 8),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.head_origin,
        center: Vec3::new(0.0, 0.24, 0.0),
        size: Vec3::new(0.54, 0.54, 0.54),
        forward: rig.head_forward,
        right: rig.player_right,
        up: rig.head_up,
        uvs: SkinBoxUvs::mc_box(32, 0, 8, 8, 8),
        is_overlay: true,
    }));

    // 2. Torso + Jacket overlay
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.body_origin,
        center: rig.torso_center,
        size: Vec3::new(0.48, 0.72, 0.24),
        forward: rig.torso_forward,
        right: rig.player_right,
        up: rig.torso_up,
        uvs: SkinBoxUvs::mc_box(16, 16, 8, 12, 4),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.body_origin,
        center: rig.torso_center,
        size: Vec3::new(0.51, 0.75, 0.27),
        forward: rig.torso_forward,
        right: rig.player_right,
        up: rig.torso_up,
        uvs: SkinBoxUvs::mc_box(16, 32, 8, 12, 4),
        is_overlay: true,
    }));

    // 3. Left arm + Left sleeve overlay
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.left_shoulder_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(rig.arm_w_world, 0.72, 0.24),
        forward: rig.left_arm_forward,
        right: rig.player_right,
        up: rig.left_arm_up,
        uvs: SkinBoxUvs::mc_box(32, 48, rig.arm_w_px, 12, 4),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.left_shoulder_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(rig.arm_w_world + 0.03, 0.75, 0.27),
        forward: rig.left_arm_forward,
        right: rig.player_right,
        up: rig.left_arm_up,
        uvs: SkinBoxUvs::mc_box(48, 48, rig.arm_w_px, 12, 4),
        is_overlay: true,
    }));

    // 4. Right arm + Right sleeve overlay
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.right_shoulder_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(rig.arm_w_world, 0.72, 0.24),
        forward: rig.right_arm_forward,
        right: rig.player_right,
        up: rig.right_arm_up,
        uvs: SkinBoxUvs::mc_box(40, 16, rig.arm_w_px, 12, 4),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.right_shoulder_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(rig.arm_w_world + 0.03, 0.75, 0.27),
        forward: rig.right_arm_forward,
        right: rig.player_right,
        up: rig.right_arm_up,
        uvs: SkinBoxUvs::mc_box(40, 32, rig.arm_w_px, 12, 4),
        is_overlay: true,
    }));

    // 5. Left leg + Left pants overlay
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.left_hip_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(0.24, 0.72, 0.24),
        forward: rig.left_leg_forward,
        right: rig.player_right,
        up: rig.left_leg_up,
        uvs: SkinBoxUvs::mc_box(16, 48, 4, 12, 4),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.left_hip_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(0.27, 0.75, 0.27),
        forward: rig.left_leg_forward,
        right: rig.player_right,
        up: rig.left_leg_up,
        uvs: SkinBoxUvs::mc_box(0, 48, 4, 12, 4),
        is_overlay: true,
    }));

    // 6. Right leg + Right pants overlay
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.right_hip_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(0.24, 0.72, 0.24),
        forward: rig.right_leg_forward,
        right: rig.player_right,
        up: rig.right_leg_up,
        uvs: SkinBoxUvs::mc_box(0, 16, 4, 12, 4),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: rig.right_hip_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(0.27, 0.75, 0.27),
        forward: rig.right_leg_forward,
        right: rig.player_right,
        up: rig.right_leg_up,
        uvs: SkinBoxUvs::mc_box(0, 32, 4, 12, 4),
        is_overlay: true,
    }));

    emit_armor_with_rig(&rig, armor, |armor_part| {
        emit(SkinnedModelPart::Armor(armor_part));
    });

    held_block
        .filter(|&blk| blk != BlockId::Air)
        .map(|blk| PlayerHeldItemPose {
            block: blk,
            pos: rig.right_shoulder_origin + rig.right_arm_forward * 0.22 - rig.right_arm_up * 0.50,
            right: rig.player_right,
            up: rig.right_arm_up,
            forward: rig.right_arm_forward,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_armor_emits_only_equipped_overlay_pieces_without_z_fighting() {
        let armor = [
            Some(ItemStack::new(BlockId::DiamondHelmet, 1)),
            Some(ItemStack::new(BlockId::IronChestplate, 1)),
            Some(ItemStack::new(BlockId::GoldLeggings, 1)),
            Some(ItemStack::new(BlockId::LeatherBoots, 1)),
        ];
        let mut parts = Vec::new();
        emit_skinned_player_model_parts(
            Vec3::zero(),
            0.0,
            0.0,
            0.0,
            0.0,
            false,
            SkinModelVariant::Classic,
            None,
            &armor,
            |p| parts.push(p),
        );
        // 12 skin+overlay cuboids + 1 helmet + 3 chestplate + 3 leggings + 2 boots = 21 parts
        assert_eq!(parts.len(), 21);

        let armor_boxes: Vec<ArmorOverlayPart> = parts
            .iter()
            .filter_map(|p| match p {
                SkinnedModelPart::Armor(a) => Some(*a),
                _ => None,
            })
            .collect();
        assert_eq!(armor_boxes.len(), 9);
        assert!(armor_boxes.iter().all(|a| a.box_part.is_overlay));

        // Partial armor: only helmet + boots -> 3 armor parts (1 helmet + 2 boots)
        let partial = [
            Some(ItemStack::new(BlockId::DiamondHelmet, 1)),
            None,
            None,
            Some(ItemStack::new(BlockId::DiamondBoots, 1)),
        ];
        let mut partial_armor = Vec::new();
        emit_armor_overlay_parts(
            Vec3::zero(),
            0.0,
            0.0,
            0.0,
            0.0,
            false,
            SkinModelVariant::Classic,
            &partial,
            |a| partial_armor.push(a),
        );
        assert_eq!(partial_armor.len(), 3);
        assert_eq!(partial_armor[0].box_part.uvs, HELMET_UVS);
        assert_eq!(partial_armor[1].box_part.uvs, BOOTS_UVS);

        // Non-overlapping XZ extents prevent z-fighting between chest/waist and boots/legs
        let chest_torso = armor_boxes.iter().find(|a| a.box_part.uvs == CHEST_TORSO_UVS).unwrap();
        let leg_waist = armor_boxes.iter().find(|a| a.box_part.uvs == LEGGINGS_WAIST_UVS).unwrap();
        assert!(chest_torso.box_part.size.x > leg_waist.box_part.size.x);
        assert!(chest_torso.box_part.size.z > leg_waist.box_part.size.z);

        let leg = armor_boxes.iter().find(|a| a.box_part.uvs == LEGGINGS_LEG_UVS).unwrap();
        let boot = armor_boxes.iter().find(|a| a.box_part.uvs == BOOTS_UVS).unwrap();
        assert!(boot.box_part.size.x > leg.box_part.size.x);
        assert!(boot.box_part.size.z > leg.box_part.size.z);
    }
}
