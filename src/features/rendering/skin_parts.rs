//! Minecraft 64x64 player skin UV mapping and articulated body/overlay box emitter.
//! Supports Classic (4px arm) and Slim (3px arm) variants plus hat/jacket/sleeve/pants overlays.
//! Strictly platform-agnostic (zero `#[cfg]`).

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::player::{ItemStack, SkinModelVariant};

use super::player_parts::{armor_material_texture, PlayerBoxPart, PlayerHeldItemPose};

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

/// Either a 64x64 skinned body/overlay box or an atlas-textured armor box.
#[derive(Copy, Clone, Debug)]
pub enum SkinnedModelPart {
    Skin(SkinBoxPart),
    Armor(PlayerBoxPart),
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

    // 1. Head + Hat overlay
    let head_origin = pos + player_up * (1.44 - sneak_y_drop) + sneak_forward;
    let head_forward = (player_forward * pitch.cos() + player_up * pitch.sin()).normalized();
    let head_up = (player_up * pitch.cos() - player_forward * pitch.sin()).normalized();
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: head_origin,
        center: Vec3::new(0.0, 0.24, 0.0),
        size: Vec3::new(0.48, 0.48, 0.48),
        forward: head_forward,
        right: player_right,
        up: head_up,
        uvs: SkinBoxUvs::mc_box(0, 0, 8, 8, 8),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: head_origin,
        center: Vec3::new(0.0, 0.24, 0.0),
        size: Vec3::new(0.54, 0.54, 0.54),
        forward: head_forward,
        right: player_right,
        up: head_up,
        uvs: SkinBoxUvs::mc_box(32, 0, 8, 8, 8),
        is_overlay: true,
    }));

    if let Some(helmet) = &armor[0] {
        if let Some(tex) = armor_material_texture(helmet.block) {
            emit(SkinnedModelPart::Armor(PlayerBoxPart::uniform(
                head_origin,
                Vec3::new(0.0, 0.25, 0.0),
                Vec3::new(0.56, 0.56, 0.56),
                head_forward,
                player_right,
                head_up,
                tex,
            )));
        }
    }

    // 2. Torso + Jacket overlay
    let body_origin = pos + player_up * 0.72;
    let torso_forward =
        (player_forward * sneak_torso_pitch.cos() - player_up * sneak_torso_pitch.sin()).normalized();
    let torso_up =
        (player_up * sneak_torso_pitch.cos() + player_forward * sneak_torso_pitch.sin()).normalized();
    let torso_center = Vec3::new(0.0, 0.36 - sneak_y_drop * 0.5, 0.0) + sneak_forward * 0.5;
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: body_origin,
        center: torso_center,
        size: Vec3::new(0.48, 0.72, 0.24),
        forward: torso_forward,
        right: player_right,
        up: torso_up,
        uvs: SkinBoxUvs::mc_box(16, 16, 8, 12, 4),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: body_origin,
        center: torso_center,
        size: Vec3::new(0.51, 0.75, 0.27),
        forward: torso_forward,
        right: player_right,
        up: torso_up,
        uvs: SkinBoxUvs::mc_box(16, 32, 8, 12, 4),
        is_overlay: true,
    }));

    // 3. Left arm + Left sleeve overlay (exact 12px = 0.72 height, +0.25px/side overlay)
    let left_shoulder_origin =
        pos - player_right * shoulder_offset + player_up * (1.44 - sneak_y_drop) + sneak_forward * 0.5;
    let left_arm_pitch = -leg_swing;
    let left_arm_forward =
        (player_forward * left_arm_pitch.cos() + player_up * left_arm_pitch.sin()).normalized();
    let left_arm_up =
        (player_up * left_arm_pitch.cos() - player_forward * left_arm_pitch.sin()).normalized();
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: left_shoulder_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(arm_w_world, 0.72, 0.24),
        forward: left_arm_forward,
        right: player_right,
        up: left_arm_up,
        uvs: SkinBoxUvs::mc_box(32, 48, arm_w_px, 12, 4),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: left_shoulder_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(arm_w_world + 0.03, 0.75, 0.27),
        forward: left_arm_forward,
        right: player_right,
        up: left_arm_up,
        uvs: SkinBoxUvs::mc_box(48, 48, arm_w_px, 12, 4),
        is_overlay: true,
    }));

    // 4. Right arm + Right sleeve overlay
    let arm_swing_angle = if swing_progress > 0.0 {
        let swing = (swing_progress * std::f32::consts::PI).sin() * 1.3;
        leg_swing * 0.3 + swing
    } else {
        leg_swing
    };
    let right_shoulder_origin =
        pos + player_right * shoulder_offset + player_up * (1.44 - sneak_y_drop) + sneak_forward * 0.5;
    let right_arm_forward =
        (player_forward * arm_swing_angle.cos() + player_up * arm_swing_angle.sin()).normalized();
    let right_arm_up =
        (player_up * arm_swing_angle.cos() - player_forward * arm_swing_angle.sin()).normalized();
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: right_shoulder_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(arm_w_world, 0.72, 0.24),
        forward: right_arm_forward,
        right: player_right,
        up: right_arm_up,
        uvs: SkinBoxUvs::mc_box(40, 16, arm_w_px, 12, 4),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: right_shoulder_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(arm_w_world + 0.03, 0.75, 0.27),
        forward: right_arm_forward,
        right: player_right,
        up: right_arm_up,
        uvs: SkinBoxUvs::mc_box(40, 32, arm_w_px, 12, 4),
        is_overlay: true,
    }));

    if let Some(chest) = &armor[1] {
        if let Some(tex) = armor_material_texture(chest.block) {
            emit(SkinnedModelPart::Armor(PlayerBoxPart::uniform(
                body_origin,
                torso_center,
                Vec3::new(0.55, 0.74, 0.33),
                torso_forward,
                player_right,
                torso_up,
                tex,
            )));
            for &(shoulder_origin, arm_forward, arm_up) in &[
                (left_shoulder_origin, left_arm_forward, left_arm_up),
                (right_shoulder_origin, right_arm_forward, right_arm_up),
            ] {
                emit(SkinnedModelPart::Armor(PlayerBoxPart::uniform(
                    shoulder_origin,
                    Vec3::new(0.0, -0.16, 0.0),
                    Vec3::new(arm_w_world + 0.05, 0.36, 0.29),
                    arm_forward,
                    player_right,
                    arm_up,
                    tex,
                )));
            }
        }
    }

    let held_pose = held_block
        .filter(|&blk| blk != BlockId::Air)
        .map(|blk| PlayerHeldItemPose {
            block: blk,
            pos: right_shoulder_origin + right_arm_forward * 0.22 - right_arm_up * 0.50,
            right: player_right,
            up: right_arm_up,
            forward: right_arm_forward,
        });

    // 5. Left leg + Left pants overlay (legs meet cleanly at x = ±0.12 like Minecraft)
    let left_hip_origin = pos - player_right * 0.12 + player_up * 0.72;
    let left_leg_pitch = leg_swing;
    let left_leg_forward =
        (player_forward * left_leg_pitch.cos() + player_up * left_leg_pitch.sin()).normalized();
    let left_leg_up =
        (player_up * left_leg_pitch.cos() - player_forward * left_leg_pitch.sin()).normalized();
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: left_hip_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(0.24, 0.72, 0.24),
        forward: left_leg_forward,
        right: player_right,
        up: left_leg_up,
        uvs: SkinBoxUvs::mc_box(16, 48, 4, 12, 4),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: left_hip_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(0.27, 0.75, 0.27),
        forward: left_leg_forward,
        right: player_right,
        up: left_leg_up,
        uvs: SkinBoxUvs::mc_box(0, 48, 4, 12, 4),
        is_overlay: true,
    }));

    // 6. Right leg + Right pants overlay
    let right_hip_origin = pos + player_right * 0.12 + player_up * 0.72;
    let right_leg_pitch = -leg_swing;
    let right_leg_forward =
        (player_forward * right_leg_pitch.cos() + player_up * right_leg_pitch.sin()).normalized();
    let right_leg_up =
        (player_up * right_leg_pitch.cos() - player_forward * right_leg_pitch.sin()).normalized();
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: right_hip_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(0.24, 0.72, 0.24),
        forward: right_leg_forward,
        right: player_right,
        up: right_leg_up,
        uvs: SkinBoxUvs::mc_box(0, 16, 4, 12, 4),
        is_overlay: false,
    }));
    emit(SkinnedModelPart::Skin(SkinBoxPart {
        origin: right_hip_origin,
        center: Vec3::new(0.0, -0.36, 0.0),
        size: Vec3::new(0.27, 0.75, 0.27),
        forward: right_leg_forward,
        right: player_right,
        up: right_leg_up,
        uvs: SkinBoxUvs::mc_box(0, 32, 4, 12, 4),
        is_overlay: true,
    }));

    if let Some(legs) = &armor[2] {
        if let Some(tex) = armor_material_texture(legs.block) {
            emit(SkinnedModelPart::Armor(PlayerBoxPart::uniform(
                body_origin,
                Vec3::new(0.0, 0.12 - sneak_y_drop * 0.5, 0.0) + sneak_forward * 0.5,
                Vec3::new(0.54, 0.24, 0.32),
                torso_forward,
                player_right,
                torso_up,
                tex,
            )));
            for &(hip_origin, leg_forward, leg_up) in &[
                (left_hip_origin, left_leg_forward, left_leg_up),
                (right_hip_origin, right_leg_forward, right_leg_up),
            ] {
                emit(SkinnedModelPart::Armor(PlayerBoxPart::uniform(
                    hip_origin,
                    Vec3::new(0.0, -0.24, 0.0),
                    Vec3::new(0.29, 0.48, 0.29),
                    leg_forward,
                    player_right,
                    leg_up,
                    tex,
                )));
            }
        }
    }

    if let Some(boots) = &armor[3] {
        if let Some(tex) = armor_material_texture(boots.block) {
            for &(hip_origin, leg_forward, leg_up) in &[
                (left_hip_origin, left_leg_forward, left_leg_up),
                (right_hip_origin, right_leg_forward, right_leg_up),
            ] {
                emit(SkinnedModelPart::Armor(PlayerBoxPart::uniform(
                    hip_origin,
                    Vec3::new(0.0, -0.58, 0.0),
                    Vec3::new(0.30, 0.28, 0.30),
                    leg_forward,
                    player_right,
                    leg_up,
                    tex,
                )));
            }
        }
    }

    held_pose
}
