//! Articulated 3rd-person player model, armor overlays, remote player, and floating nametag rendering.
//! Zero platform `#[cfg]`.

use crate::core::math::{Mat4, Vec3};
use crate::features::blocks::BlockId;
use crate::features::physics::STANDING_EYE_OFFSET;
use crate::features::player::{Camera, ItemStack, RustcraftSkin, SkinModelVariant};
use crate::features::rendering::{
    armor_overlay_skin, compute_offhand_held_pose, emit_armor_overlay_parts,
    emit_player_model_parts, emit_skinned_player_model_parts, font, SkinnedModelPart,
};

use super::types::Renderer;

impl Renderer {
    #[allow(clippy::too_many_arguments)]
    pub fn draw_player_model(
        &mut self,
        pos: Vec3,
        yaw: f32,
        pitch: f32,
        walk_phase: f32,
        swing_progress: f32,
        is_sneaking: bool,
        hurt_tint: f32,
        nickname: Option<&str>,
        held_block: Option<BlockId>,
        armor: &[Option<ItemStack>; 4],
        camera: &Camera,
        view_proj: &Mat4,
    ) {
        self.draw_player_model_with_skin(
            pos,
            yaw,
            pitch,
            walk_phase,
            swing_progress,
            is_sneaking,
            hurt_tint,
            nickname,
            held_block,
            armor,
            None,
            camera,
            view_proj,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_player_model_with_skin(
        &mut self,
        pos: Vec3,
        yaw: f32,
        pitch: f32,
        walk_phase: f32,
        swing_progress: f32,
        is_sneaking: bool,
        hurt_tint: f32,
        nickname: Option<&str>,
        held_block: Option<BlockId>,
        armor: &[Option<ItemStack>; 4],
        skin: Option<&RustcraftSkin>,
        camera: &Camera,
        view_proj: &Mat4,
    ) {
        let camera_pos = camera.position;
        let held_pose = if let Some(skin) = skin {
            emit_skinned_player_model_parts(
                pos,
                yaw,
                pitch,
                walk_phase,
                swing_progress,
                is_sneaking,
                skin.variant,
                held_block,
                armor,
                |part| match part {
                    SkinnedModelPart::Skin(part) => {
                        self.draw_skinned_oriented_box(&part, skin, hurt_tint, camera_pos, view_proj);
                    }
                    SkinnedModelPart::Armor(armor_box) => {
                        self.draw_skinned_oriented_box(
                            &armor_box.box_part,
                            armor_overlay_skin(armor_box.material),
                            hurt_tint,
                            camera_pos,
                            view_proj,
                        );
                    }
                },
            )
        } else {
            let held = emit_player_model_parts(
                pos,
                yaw,
                pitch,
                walk_phase,
                swing_progress,
                is_sneaking,
                held_block,
                &[None, None, None, None],
                |part| {
                    self.draw_oriented_box(
                        part.origin,
                        part.center,
                        part.size,
                        part.forward,
                        part.right,
                        part.up,
                        part.tex_top,
                        part.tex_bottom,
                        part.tex_front,
                        part.tex_back,
                        part.tex_left,
                        part.tex_right,
                        hurt_tint,
                        camera_pos,
                        view_proj,
                    );
                },
            );
            emit_armor_overlay_parts(
                pos,
                yaw,
                pitch,
                walk_phase,
                swing_progress,
                is_sneaking,
                SkinModelVariant::Classic,
                armor,
                |armor_box| {
                    self.draw_skinned_oriented_box(
                        &armor_box.box_part,
                        armor_overlay_skin(armor_box.material),
                        hurt_tint,
                        camera_pos,
                        view_proj,
                    );
                },
            );
            held
        };

        if let Some(held) = held_pose {
            self.draw_item_3d_oriented(
                held.block,
                held.pos,
                held.right,
                held.up,
                held.forward,
                0.85,
                view_proj,
            );
        }

        if let Some(nick) = nickname {
            self.draw_floating_nametag(pos, nick, view_proj);
        }
    }

    /// Projects and draws a floating player nametag above the given feet position into `color_buffer`.
    pub fn draw_floating_nametag(&mut self, feet_pos: Vec3, nickname: &str, view_proj: &Mat4) {
        self.draw_floating_nametag_alpha(feet_pos, nickname, 1.0, view_proj);
    }

    /// Projects and draws a floating player nametag with distance-based alpha fade `[0.0, 1.0]`.
    pub fn draw_floating_nametag_alpha(
        &mut self,
        feet_pos: Vec3,
        nickname: &str,
        alpha: f32,
        view_proj: &Mat4,
    ) {
        self.draw_floating_nametag_ex(feet_pos, nickname, alpha, None, view_proj);
    }

    /// Projects and draws a floating player nametag and optional overhead health bar `(hp, max_hp)`.
    pub fn draw_floating_nametag_ex(
        &mut self,
        feet_pos: Vec3,
        nickname: &str,
        alpha: f32,
        health_bar: Option<(f32, f32)>,
        view_proj: &Mat4,
    ) {
        let alpha = alpha.clamp(0.0, 1.0);
        if alpha <= 0.01 {
            return;
        }
        let tag_pos = feet_pos + Vec3::new(0.0, 2.22, 0.0);
        self.draw_floating_lines_alpha(tag_pos, &[nickname.to_string()], alpha, view_proj);
        if let Some((hp, max_hp)) = health_bar {
            if max_hp > 0.0 && hp.is_finite() && max_hp.is_finite() {
                let clip = view_proj.transform_point(tag_pos);
                if clip[3] > 0.2 {
                    let ndc_x = clip[0] / clip[3];
                    let ndc_y = clip[1] / clip[3];
                    if (-1.15..=1.15).contains(&ndc_x) && (-1.15..=1.15).contains(&ndc_y) {
                        let sx = ((ndc_x * 0.5 + 0.5) * self.width as f32) as i32;
                        let base_sy = ((1.0 - (ndc_y * 0.5 + 0.5)) * self.height as f32) as i32;
                        let ratio = (hp / max_hp).clamp(0.0, 1.0);
                        let fill_w = (ratio * 36.0).round() as i32;
                        let frame_bg = crate::ui::draw::pack_color(0.0, 0.0, 0.0);
                        let fill_color = if ratio > 0.5 {
                            crate::ui::draw::pack_color(0.22, 0.86, 0.28)
                        } else if ratio >= 0.25 {
                            crate::ui::draw::pack_color(0.95, 0.80, 0.16)
                        } else {
                            crate::ui::draw::pack_color(0.92, 0.22, 0.20)
                        };
                        crate::ui::draw::fill_rect_alpha(
                            &mut self.color_buffer,
                            self.width,
                            self.height,
                            sx - 19,
                            base_sy + 5,
                            38,
                            5,
                            frame_bg,
                            0.65 * alpha,
                        );
                        if fill_w > 0 {
                            crate::ui::draw::fill_rect_alpha(
                                &mut self.color_buffer,
                                self.width,
                                self.height,
                                sx - 18,
                                base_sy + 6,
                                fill_w,
                                3,
                                fill_color,
                                alpha,
                            );
                        }
                    }
                }
            }
        }
    }

    /// Projects and draws one or more centered floating 3D billboard text lines (supporting `&0..&f` color codes).
    pub fn draw_floating_lines(&mut self, world_pos: Vec3, lines: &[String], view_proj: &Mat4) {
        self.draw_floating_lines_alpha(world_pos, lines, 1.0, view_proj);
    }

    /// Projects and draws centered floating 3D billboard text lines with alpha fade `[0.0, 1.0]`.
    pub fn draw_floating_lines_alpha(
        &mut self,
        world_pos: Vec3,
        lines: &[String],
        alpha: f32,
        view_proj: &Mat4,
    ) {
        let alpha = alpha.clamp(0.0, 1.0);
        if lines.is_empty() || alpha <= 0.01 {
            return;
        }
        let clip = view_proj.transform_point(world_pos);
        if clip[3] <= 0.2 {
            return;
        }
        let ndc_x = clip[0] / clip[3];
        let ndc_y = clip[1] / clip[3];
        if !(-1.15..=1.15).contains(&ndc_x) || !(-1.15..=1.15).contains(&ndc_y) {
            return;
        }
        let sx = ((ndc_x * 0.5 + 0.5) * self.width as f32) as i32;
        let base_sy = ((1.0 - (ndc_y * 0.5 + 0.5)) * self.height as f32) as i32;
        let line_h = 14i32;
        let total_h = (lines.len() as i32) * line_h;
        let start_y = base_sy - total_h / 2;
        let bg = crate::ui::draw::pack_color(0.0, 0.0, 0.0);

        for (idx, raw_line) in lines.iter().enumerate() {
            let (clean, color) = parse_leading_color_code(raw_line);
            if clean.is_empty() {
                continue;
            }
            let ntw = font::measure_text(clean, 1, 1);
            let sy = start_y + (idx as i32) * line_h;
            crate::ui::draw::fill_rect_alpha(
                &mut self.color_buffer,
                self.width,
                self.height,
                sx - ntw / 2 - 4,
                sy - 2,
                ntw + 8,
                13,
                bg,
                0.58 * alpha,
            );
            crate::ui::draw::draw_text_colored_shadowed_alpha(
                &mut self.color_buffer,
                self.width,
                self.height,
                clean,
                sx - ntw / 2,
                sy,
                1,
                1,
                color,
                alpha,
            );
        }
    }

    pub fn draw_remote_player(
        &mut self,
        player: &crate::net::RemotePlayer,
        camera: &Camera,
        view_proj: &Mat4,
    ) {
        self.draw_remote_player_with_skin(player, None, camera, view_proj);
    }

    pub fn draw_remote_player_with_skin(
        &mut self,
        player: &crate::net::RemotePlayer,
        skin: Option<&RustcraftSkin>,
        camera: &Camera,
        view_proj: &Mat4,
    ) {
        self.draw_remote_player_with_skin_and_tag(player, skin, 1.0, false, camera, view_proj);
    }

    pub fn draw_remote_player_with_skin_and_tag(
        &mut self,
        player: &crate::net::RemotePlayer,
        skin: Option<&RustcraftSkin>,
        nametag_alpha: f32,
        show_health_bar: bool,
        camera: &Camera,
        view_proj: &Mat4,
    ) {
        let feet_pos = Vec3::new(
            player.pos.x,
            player.pos.y - STANDING_EYE_OFFSET,
            player.pos.z,
        );
        let hurt_tint = if player.hurt_timer > 0.0 { 0.65 } else { 0.0 };
        self.draw_player_model_with_skin(
            feet_pos,
            player.yaw,
            player.pitch,
            player.walk_phase,
            0.0,
            player.is_sneaking,
            hurt_tint,
            None,
            player.held_item,
            &player.armor,
            skin,
            camera,
            view_proj,
        );
        if nametag_alpha > 0.01 {
            let health_bar = show_health_bar.then_some((player.health, player.max_health));
            self.draw_floating_nametag_ex(
                feet_pos,
                &player.nickname,
                nametag_alpha,
                health_bar,
                view_proj,
            );
        }
        if let Some(off) = compute_offhand_held_pose(
            feet_pos,
            player.yaw,
            player.walk_phase,
            player.is_sneaking,
            player.offhand_item,
        ) {
            self.draw_item_3d_oriented(
                off.block,
                off.pos,
                off.right,
                off.up,
                off.forward,
                0.75,
                view_proj,
            );
        }
    }
}

/// Computes distance-based nametag opacity in `[0.0, 1.0]` (`max_distance <= 0.0` disables nametags).
#[inline]
pub fn nametag_distance_alpha(distance: f32, max_distance: f32) -> f32 {
    if !max_distance.is_finite() || max_distance <= 0.0 || !distance.is_finite() || distance >= max_distance {
        return 0.0;
    }
    let fade_start = max_distance * 0.65;
    if distance <= fade_start {
        1.0
    } else {
        ((max_distance - distance) / (max_distance - fade_start)).clamp(0.0, 1.0)
    }
}

fn parse_leading_color_code(raw: &str) -> (&str, u32) {
    let default_color = crate::ui::draw::pack_color(1.0, 1.0, 1.0);
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'&' {
        let color = match bytes[1].to_ascii_lowercase() {
            b'0' => Some(crate::ui::draw::pack_color(0.12, 0.12, 0.14)),
            b'1' => Some(crate::ui::draw::pack_color(0.0, 0.0, 0.67)),
            b'2' => Some(crate::ui::draw::pack_color(0.0, 0.67, 0.0)),
            b'3' => Some(crate::ui::draw::pack_color(0.0, 0.67, 0.67)),
            b'4' => Some(crate::ui::draw::pack_color(0.67, 0.0, 0.0)),
            b'5' => Some(crate::ui::draw::pack_color(0.67, 0.0, 0.67)),
            b'6' => Some(crate::ui::draw::pack_color(1.0, 0.67, 0.0)),
            b'7' => Some(crate::ui::draw::pack_color(0.67, 0.67, 0.67)),
            b'8' => Some(crate::ui::draw::pack_color(0.38, 0.38, 0.40)),
            b'9' => Some(crate::ui::draw::pack_color(0.33, 0.33, 1.0)),
            b'a' => Some(crate::ui::draw::pack_color(0.33, 1.0, 0.33)),
            b'b' => Some(crate::ui::draw::pack_color(0.33, 1.0, 1.0)),
            b'c' => Some(crate::ui::draw::pack_color(1.0, 0.33, 0.33)),
            b'd' => Some(crate::ui::draw::pack_color(1.0, 0.33, 1.0)),
            b'e' => Some(crate::ui::draw::pack_color(1.0, 1.0, 0.33)),
            b'f' | b'r' => Some(default_color),
            _ => None,
        };
        if let Some(c) = color {
            return (&raw[2..], c);
        }
    }
    (raw, default_color)
}
