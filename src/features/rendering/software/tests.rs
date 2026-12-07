//! Unit tests for software triangle orientation and shared PC/Vita rendering primitives.

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::player::ItemStack;
use crate::features::rendering::atlas::{
    TextureId, TextureRenderPass, BUILTIN_TEXTURE_COUNT, CUSTOM_TEXTURE_LAYERS,
};
use crate::features::rendering::clouds::compute_cloud_color;
use crate::features::rendering::{
    chunk_spawn_y_offset, compute_entity_light_rgb, compute_offhand_held_pose,
    emit_player_model_parts,
};

use super::clip::orient_screen_triangle;
use super::types::ScreenVertAO;

fn screen_vert(x: f32, y: f32) -> ScreenVertAO {
    ScreenVertAO {
        x,
        y,
        inv_w: 1.0,
        uv_over_w: (0.0, 0.0),
        ao_over_w: 1.0,
        sky_light_over_w: 1.0,
        block_light_over_w: 0.0,
    }
}

#[test]
fn water_triangles_are_visible_from_both_sides() {
    let a = screen_vert(0.0, 0.0);
    let b = screen_vert(1.0, 0.0);
    let c = screen_vert(0.0, 1.0);

    assert!(orient_screen_triangle(a, b, c, TextureId::Water).is_some());
    assert!(orient_screen_triangle(a, c, b, TextureId::Water).is_some());
    assert!(orient_screen_triangle(a, b, c, TextureId::Glass).is_none());
}

#[test]
fn texture_id_layer_roundtrip_and_render_passes() {
    let total = BUILTIN_TEXTURE_COUNT as u32 + CUSTOM_TEXTURE_LAYERS;
    assert_eq!(total, 256);
    for layer in 0..total {
        assert_eq!(TextureId::from_layer(layer).layer(), layer);
    }

    assert_eq!(TextureId::Water.render_pass(), TextureRenderPass::Transparent);
    assert_eq!(TextureId::Glass.render_pass(), TextureRenderPass::Transparent);
    assert_eq!(TextureId::Leaves.render_pass(), TextureRenderPass::Cutout);
    assert_eq!(TextureId::Torch.render_pass(), TextureRenderPass::Cutout);
    assert_eq!(TextureId::Kelp.render_pass(), TextureRenderPass::Cutout);
    assert_eq!(TextureId::Seagrass.render_pass(), TextureRenderPass::Cutout);
    assert_eq!(TextureId::Stone.render_pass(), TextureRenderPass::Opaque);
    assert_eq!(TextureId::Dirt.render_pass(), TextureRenderPass::Opaque);
    assert_eq!(TextureId::Planks.render_pass(), TextureRenderPass::Opaque);
}

#[test]
fn shared_cloud_color_day_night_and_storm_curves() {
    let day = compute_cloud_color(1.0, [0.7, 0.8, 0.9], 0.0, 0.0);
    let night = compute_cloud_color(0.0, [0.05, 0.06, 0.12], 0.0, 0.0);
    let storm = compute_cloud_color(1.0, [0.5, 0.55, 0.6], 1.0, 1.0);

    assert!(day[0] > night[0] && day[1] > night[1] && day[2] > night[2]);
    assert!(storm[0] < day[0] && storm[1] < day[1] && storm[2] < day[2]);
}

#[test]
fn shared_entity_light_and_chunk_spawn_curves() {
    let min_lit = compute_entity_light_rgb(0.0, 0.0, 0.0, 0.0, 0.0);
    assert_eq!(min_lit, [0.04, 0.04, 0.04]);

    let bright = compute_entity_light_rgb(1.0, 1.0, 1.0, 1.0, 1.0);
    assert_eq!(bright, [1.45, 1.45, 1.45]);

    let torch = compute_entity_light_rgb(1.0, 0.0, 0.7, 0.0, 0.0);
    assert!(torch.iter().all(|&c| (0.04..=1.45).contains(&c)));
    assert!(torch[0] > torch[1] && torch[1] > torch[2]);

    assert_eq!(chunk_spawn_y_offset(false, 0.1, 0.0), 0.0);
    assert!((chunk_spawn_y_offset(true, 0.0, 0.0) - (-14.0)).abs() < 1e-4);
    assert_eq!(chunk_spawn_y_offset(true, 0.35, 0.0), 0.0);
    let mid = chunk_spawn_y_offset(true, 0.175, 0.0);
    assert!(mid > -14.0 && mid < 0.0);
}

#[test]
fn shared_player_model_parts_and_held_pose() {
    let mut bare_parts = Vec::new();
    let none_held = emit_player_model_parts(
        Vec3::zero(),
        0.0,
        0.0,
        0.0,
        0.0,
        false,
        Some(BlockId::Air),
        &[None, None, None, None],
        |p| bare_parts.push(p),
    );
    assert_eq!(bare_parts.len(), 6);
    assert!(none_held.is_none());

    let full_armor = [
        Some(ItemStack::new(BlockId::DiamondHelmet, 1)),
        Some(ItemStack::new(BlockId::DiamondChestplate, 1)),
        Some(ItemStack::new(BlockId::DiamondLeggings, 1)),
        Some(ItemStack::new(BlockId::DiamondBoots, 1)),
    ];
    let mut armored_parts = Vec::new();
    let sword_held = emit_player_model_parts(
        Vec3::zero(),
        0.5,
        0.1,
        1.0,
        0.5,
        true,
        Some(BlockId::DiamondSword),
        &full_armor,
        |p| armored_parts.push(p),
    );
    assert_eq!(armored_parts.len(), 15);
    assert_eq!(sword_held.map(|h| h.block), Some(BlockId::DiamondSword));
}

#[test]
fn offhand_pose_and_remote_player_equipment_render_visible_pixels() {
    use crate::core::math::Mat4;
    use crate::features::net::RemotePlayer;
    use crate::features::physics::STANDING_EYE_OFFSET;
    use crate::features::player::Camera;

    assert!(compute_offhand_held_pose(Vec3::zero(), 0.0, 0.0, false, None).is_none());
    assert!(compute_offhand_held_pose(Vec3::zero(), 0.0, 0.0, false, Some(BlockId::Air)).is_none());
    let pose = compute_offhand_held_pose(Vec3::zero(), 0.0, 0.0, false, Some(BlockId::Torch))
        .expect("non-air offhand item must produce a 3rd-person held pose");
    assert_eq!(pose.block, BlockId::Torch);

    let make_remote = |held: Option<BlockId>, offhand: Option<BlockId>, armor: [Option<ItemStack>; 4]| {
        RemotePlayer {
            id: 2,
            nickname: "Bob".into(),
            pos: Vec3::new(0.0, STANDING_EYE_OFFSET, 0.0),
            target_pos: Vec3::new(0.0, STANDING_EYE_OFFSET, 0.0),
            yaw: std::f32::consts::FRAC_PI_2,
            target_yaw: std::f32::consts::FRAC_PI_2,
            pitch: 0.0,
            target_pitch: 0.0,
            is_sneaking: false,
            is_sprinting: false,
            walk_phase: 0.0,
            hurt_timer: 0.0,
            dimension: 0,
            is_dead: false,
            has_initial_pos: true,
            held_item: held,
            offhand_item: offhand,
            armor,
            health: 20.0,
            max_health: 20.0,
            eating_food: None,
            eating_fx_timer: 0.0,
        }
    };

    let mut cam = Camera::new(Vec3::new(0.0, 1.0, 3.2));
    cam.yaw = -std::f32::consts::FRAC_PI_2;
    cam.pitch = 0.0;
    let proj = Mat4::perspective(60.0f32.to_radians(), 160.0 / 120.0, 0.1, 32.0);
    let vp = proj.mul(&cam.view_matrix());

    let mut r_bare = super::Renderer::new(160, 120);
    r_bare.depth_buffer.fill(f32::INFINITY);
    r_bare.color_buffer.fill(0);
    let bare = make_remote(None, None, [None; 4]);
    r_bare.draw_remote_player(&bare, &cam, &vp);

    let mut r_eq = super::Renderer::new(160, 120);
    r_eq.depth_buffer.fill(f32::INFINITY);
    r_eq.color_buffer.fill(0);
    let equipped = make_remote(
        Some(BlockId::DiamondSword),
        Some(BlockId::Torch),
        [
            Some(ItemStack::new(BlockId::DiamondHelmet, 1)),
            Some(ItemStack::new(BlockId::IronChestplate, 1)),
            None,
            Some(ItemStack::new(BlockId::GoldBoots, 1)),
        ],
    );
    r_eq.draw_remote_player(&equipped, &cam, &vp);

    let diff_pixels = r_bare
        .color_buffer
        .iter()
        .zip(r_eq.color_buffer.iter())
        .filter(|&(&a, &b)| a != b)
        .count();
    assert!(
        diff_pixels > 50,
        "remote player with main-hand, offhand, and armor must differ visually from bare player (diff={diff_pixels})"
    );
}

#[test]
fn nametag_distance_alpha_fades_smoothly_and_disables_at_zero() {
    assert_eq!(super::nametag_distance_alpha(5.0, 0.0), 0.0);
    assert_eq!(super::nametag_distance_alpha(0.0, 100.0), 1.0);
    assert_eq!(super::nametag_distance_alpha(60.0, 100.0), 1.0);
    let mid_near = super::nametag_distance_alpha(75.0, 100.0);
    let mid_far = super::nametag_distance_alpha(90.0, 100.0);
    assert!(mid_near > mid_far && mid_far > 0.0 && mid_near < 1.0);
    assert_eq!(super::nametag_distance_alpha(100.0, 100.0), 0.0);
    assert_eq!(super::nametag_distance_alpha(150.0, 100.0), 0.0);
}

#[test]
fn overhead_health_bar_renders_with_nametag_and_respects_alpha() {
    use crate::core::math::Mat4;
    use crate::features::player::Camera;

    let mut cam = Camera::new(Vec3::new(0.0, 1.5, 4.0));
    cam.yaw = -std::f32::consts::FRAC_PI_2;
    cam.pitch = 0.0;
    let proj = Mat4::perspective(60.0f32.to_radians(), 160.0 / 120.0, 0.1, 32.0);
    let vp = proj.mul(&cam.view_matrix());
    let feet = Vec3::new(0.0, -0.5, 0.0);

    let mut r_name = super::Renderer::new(160, 120);
    r_name.color_buffer.fill(0);
    r_name.draw_floating_nametag_ex(feet, "Bob", 1.0, None, &vp);

    let mut r_hp = super::Renderer::new(160, 120);
    r_hp.color_buffer.fill(0);
    r_hp.draw_floating_nametag_ex(feet, "Bob", 1.0, Some((10.0, 20.0)), &vp);

    let extra_pixels = r_name
        .color_buffer
        .iter()
        .zip(r_hp.color_buffer.iter())
        .filter(|&(&a, &b)| a != b)
        .count();
    assert!(
        extra_pixels > 40,
        "overhead health bar must draw extra pixels below nametag (diff={extra_pixels})"
    );

    let mut r_hidden = super::Renderer::new(160, 120);
    r_hidden.color_buffer.fill(0);
    r_hidden.draw_floating_nametag_ex(feet, "Bob", 0.0, Some((10.0, 20.0)), &vp);
    assert!(r_hidden.color_buffer.iter().all(|&px| px == 0));
}

#[test]
fn entity_light_override_darkens_unlit_and_illuminates_near_torch() {
    use crate::features::entities::{Mob, MobKind};
    use crate::features::player::Camera;

    fn mean_luma(buf: &[u32]) -> f32 {
        let mut sum = 0.0f32;
        let mut count = 0usize;
        for &px in buf {
            if px != 0 {
                let r = ((px >> 16) & 0xFF) as f32;
                let g = ((px >> 8) & 0xFF) as f32;
                let b = (px & 0xFF) as f32;
                sum += 0.299 * r + 0.587 * g + 0.114 * b;
                count += 1;
            }
        }
        assert!(count > 20, "expected mob pixels to be rasterized");
        sum / count as f32
    }

    let mob = Mob::new(1, MobKind::Pig, Vec3::new(0.0, 0.0, 0.0));
    let mut cam = Camera::new(Vec3::new(0.0, 1.2, 2.8));
    cam.yaw = -std::f32::consts::FRAC_PI_2;
    cam.pitch = -0.15;
    let vp = cam.projection_matrix(160.0 / 120.0).mul(&cam.view_matrix());

    let mut r_day = super::Renderer::new(160, 120);
    r_day.fog_enabled = false;
    r_day.current_daylight = 1.0;
    r_day.color_buffer.fill(0);
    r_day.draw_mob(&mob, &cam, &vp);
    let day_luma = mean_luma(&r_day.color_buffer);

    let mut r_dark = super::Renderer::new(160, 120);
    r_dark.fog_enabled = false;
    r_dark.current_daylight = 1.0;
    r_dark.color_buffer.fill(0);
    r_dark.set_entity_light(0.0, 0.0);
    r_dark.draw_mob(&mob, &cam, &vp);
    r_dark.reset_entity_light();
    let dark_luma = mean_luma(&r_dark.color_buffer);
    assert!(
        dark_luma * 2.0 < day_luma,
        "entity_light=(0,0) must darken mob significantly (dark={dark_luma}, day={day_luma})"
    );

    let mut r_torch = super::Renderer::new(160, 120);
    r_torch.fog_enabled = false;
    r_torch.current_daylight = 0.08;
    r_torch.color_buffer.fill(0);
    r_torch.set_entity_light(0.0, 0.9);
    r_torch.draw_mob(&mob, &cam, &vp);
    r_torch.reset_entity_light();
    let torch_luma = mean_luma(&r_torch.color_buffer);
    assert!(
        torch_luma > dark_luma * 1.8,
        "entity_light=(0,0.9) must warmly light mob even at night (torch={torch_luma}, dark={dark_luma})"
    );
}

#[test]
fn leather_item_uses_flat_leather_sprite_and_leaves_armor_intact() {
    use crate::core::BlockFace;
    use crate::features::entities::item::emit_leather_boxes;
    use crate::features::rendering::ArmorMaterial;

    assert_eq!(
        BlockId::Leather.texture_id(BlockFace::Top),
        TextureId::LeatherArmor
    );
    assert_eq!(
        BlockId::Leather.texture_id(BlockFace::North),
        TextureId::LeatherArmor
    );

    let mut parts = Vec::new();
    emit_leather_boxes(
        Vec3::zero(),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        1.0,
        |_, half, tex| parts.push((half, tex)),
    );
    assert!(!parts.is_empty());
    assert!(parts.iter().any(|&(_, tex)| tex == TextureId::LeatherArmor));
    assert!(parts.iter().all(|&(half, tex)| half[2] < 0.02 && tex != TextureId::Planks));

    for armor in [
        BlockId::LeatherHelmet,
        BlockId::LeatherChestplate,
        BlockId::LeatherLeggings,
        BlockId::LeatherBoots,
    ] {
        assert_eq!(ArmorMaterial::from_block(armor), Some(ArmorMaterial::Leather));
    }
    assert_eq!(ArmorMaterial::from_block(BlockId::Leather), None);
}
