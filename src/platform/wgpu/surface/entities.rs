//! Transient 3D entity/skin/armor/cloud/weather/hand quad batcher implementing `EntityQuadSink` for WGPU.
//! Uploads dynamic vertex/index buffers once per frame and draws sub-ranges per pass.

use bytemuck::{Pod, Zeroable};

use crate::app::{CameraPerspective, RustCraftApp};
use crate::core::math::Vec3;
use crate::features::rendering::gpu_batch::{
    append_arrow_lit, append_block_break_cracks_bounds, append_chest_lid, append_clouds,
    append_dropped_item_3d_lit, append_fishing_bobber, append_hand_3d, append_item_shadow,
    append_lightning_bolts, append_mob, append_mob_lit, append_offhand_3d, append_particles,
    append_player_with_skin_lit, append_precipitation, append_tnt_lit, EntityQuadSink,
};
use crate::features::rendering::DEFAULT_ENTITY_LIGHT;
use crate::features::world::{DimensionId, PortalRenderView};
use crate::graphics::atlas::TextureId;
use crate::graphics::camera::Camera;

use super::skins::GpuSkinCache;

pub(super) const NO_TEXTURE_LAYER: u32 = u32::MAX;

/// 32-byte transient entity vertex matching `ENTITY_SHADER` locations `0..=4`.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub(super) struct WgpuEntityVertex {
    pub(super) pos: [f32; 3],
    pub(super) uv: [f32; 2],
    pub(super) texture_layer: u32,
    pub(super) color: [u8; 4],
    pub(super) tint: [u8; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(super) struct EntityGlobals {
    pub(super) view_proj: [[f32; 4]; 4],
    pub(super) camera_fog: [f32; 4],
    pub(super) fog_color: [f32; 4],
    pub(super) clip_plane: [f32; 4],
}

#[inline]
fn color_to_u8(c: [f32; 4]) -> [u8; 4] {
    [
        (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[derive(Default)]
pub(super) struct WgpuEntityBatch {
    pub(super) verts: Vec<WgpuEntityVertex>,
    pub(super) indices: Vec<u32>,
}

impl WgpuEntityBatch {
    pub(super) fn clear(&mut self) {
        self.verts.clear();
        self.indices.clear();
    }

    #[inline(always)]
    fn push_quad_raw(
        &mut self,
        c0: Vec3,
        c1: Vec3,
        c2: Vec3,
        c3: Vec3,
        uvs: [(f32, f32); 4],
        texture_layer: u32,
        color: [f32; 4],
        tint: [u8; 4],
    ) {
        let base = self.verts.len() as u32;
        let rgba = color_to_u8(color);
        self.verts.push(WgpuEntityVertex {
            pos: [c0.x, c0.y, c0.z],
            uv: [uvs[0].0, uvs[0].1],
            texture_layer,
            color: rgba,
            tint,
        });
        self.verts.push(WgpuEntityVertex {
            pos: [c1.x, c1.y, c1.z],
            uv: [uvs[1].0, uvs[1].1],
            texture_layer,
            color: rgba,
            tint,
        });
        self.verts.push(WgpuEntityVertex {
            pos: [c2.x, c2.y, c2.z],
            uv: [uvs[2].0, uvs[2].1],
            texture_layer,
            color: rgba,
            tint,
        });
        self.verts.push(WgpuEntityVertex {
            pos: [c3.x, c3.y, c3.z],
            uv: [uvs[3].0, uvs[3].1],
            texture_layer,
            color: rgba,
            tint,
        });
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

impl EntityQuadSink for WgpuEntityBatch {
    #[inline(always)]
    fn push_textured_quad(
        &mut self,
        c0: Vec3,
        c1: Vec3,
        c2: Vec3,
        c3: Vec3,
        tex: TextureId,
        color: [f32; 4],
        tint: [u8; 4],
    ) {
        self.push_quad_raw(
            c0,
            c1,
            c2,
            c3,
            [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)],
            tex.layer(),
            color,
            tint,
        );
    }

    #[inline(always)]
    fn push_untextured_quad(
        &mut self,
        c0: Vec3,
        c1: Vec3,
        c2: Vec3,
        c3: Vec3,
        color: [f32; 4],
    ) {
        self.push_quad_raw(
            c0,
            c1,
            c2,
            c3,
            [(0.0, 0.0); 4],
            NO_TEXTURE_LAYER,
            color,
            [0; 4],
        );
    }

    #[inline(always)]
    fn push_skin_quad(
        &mut self,
        c0: Vec3,
        c1: Vec3,
        c2: Vec3,
        c3: Vec3,
        uvs: [(f32, f32); 4],
        tagged_layer: u32,
        color: [f32; 4],
        tint: [u8; 4],
    ) {
        self.push_quad_raw(c0, c1, c2, c3, uvs, tagged_layer, color, tint);
    }
}

pub(super) struct EntityPassRanges {
    pub(super) opaque_fog: (u32, u32),
    pub(super) opaque_nofog: (u32, u32),
    pub(super) blend_fog: (u32, u32),
    pub(super) blend_nofog: (u32, u32),
    pub(super) hand: (u32, u32),
    pub(super) portal_entities: [(u32, u32); 2],
}

/// Dynamic vertex/index GPU buffers for transient per-frame entity batches.
pub(super) struct WgpuEntityBuffers {
    pub(super) vbo: ::wgpu::Buffer,
    pub(super) ibo: ::wgpu::Buffer,
    vbo_cap: usize,
    ibo_cap: usize,
}

impl WgpuEntityBuffers {
    pub(super) fn new(device: &::wgpu::Device) -> Self {
        let vbo_cap = 64 * 1024;
        let ibo_cap = 32 * 1024;
        let vbo = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some("RustCraft entity VBO"),
            size: vbo_cap as u64,
            usage: ::wgpu::BufferUsages::VERTEX | ::wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ibo = device.create_buffer(&::wgpu::BufferDescriptor {
            label: Some("RustCraft entity IBO"),
            size: ibo_cap as u64,
            usage: ::wgpu::BufferUsages::INDEX | ::wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            vbo,
            ibo,
            vbo_cap,
            ibo_cap,
        }
    }

    pub(super) fn upload(
        &mut self,
        device: &::wgpu::Device,
        queue: &::wgpu::Queue,
        batch: &WgpuEntityBatch,
    ) {
        if batch.indices.is_empty() {
            return;
        }
        let v_bytes: &[u8] = bytemuck::cast_slice(&batch.verts);
        let i_bytes: &[u8] = bytemuck::cast_slice(&batch.indices);
        if v_bytes.len() > self.vbo_cap {
            self.vbo_cap = v_bytes.len().next_power_of_two();
            self.vbo = device.create_buffer(&::wgpu::BufferDescriptor {
                label: Some("RustCraft entity VBO"),
                size: self.vbo_cap as u64,
                usage: ::wgpu::BufferUsages::VERTEX | ::wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if i_bytes.len() > self.ibo_cap {
            self.ibo_cap = i_bytes.len().next_power_of_two();
            self.ibo = device.create_buffer(&::wgpu::BufferDescriptor {
                label: Some("RustCraft entity IBO"),
                size: self.ibo_cap as u64,
                usage: ::wgpu::BufferUsages::INDEX | ::wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.vbo, 0, v_bytes);
        queue.write_buffer(&self.ibo, 0, i_bytes);
    }
}

/// Collects all world entities, custom skins, armor, clouds, weather, break cracks, held items, and portal entities.
#[allow(clippy::too_many_arguments)]
pub(super) fn collect_world_entities(
    batch: &mut WgpuEntityBatch,
    skin_cache: &mut GpuSkinCache,
    queue: &::wgpu::Queue,
    app: &mut RustCraftApp,
    cam: &Camera,
    daylight: f32,
    brightness: f32,
    fog_col: [f32; 3],
    is_occluded: bool,
    is_menu_backdrop: bool,
    portal_views: &[PortalRenderView],
) -> EntityPassRanges {
    batch.clear();
    const LIGHT_DT: f32 = 1.0 / 60.0;

    let a1_start = 0u32;
    if app.camera_perspective != CameraPerspective::FirstPerson && !is_menu_backdrop {
        let feet_pos = Vec3::new(
            app.camera.position.x,
            app.camera.position.y - app.current_eye_offset,
            app.camera.position.z,
        );
        let held = app.player.inventory.hotbar[app.player.selected_hotbar_slot as usize]
            .map(|s| s.block);
        let offhand = app.player.inventory.offhand.map(|s| s.block);
        let swing = app.break_progress.max(app.hand_animation);
        let hurt = if app.damage_tilt_timer > 0.0 { 0.65 } else { 0.0 };
        let light = app.sample_entity_light(0, feet_pos, 0.6, LIGHT_DT);
        let resolved_skin = skin_cache.resolve(queue, app.local_skin.as_ref());
        append_player_with_skin_lit(
            batch,
            feet_pos,
            app.camera.yaw,
            app.camera.pitch,
            app.walk_phase,
            swing,
            app.crouch_toggled,
            hurt,
            held,
            offhand,
            &app.player.inventory.armor,
            resolved_skin,
            cam.position,
            daylight,
            brightness,
            light,
        );
    }

    let active_dim = app.world.active_dimension.to_u8();
    let remote_ids: Vec<(u32, Vec3)> = app
        .net_client
        .as_ref()
        .map(|client| {
            client
                .remote_players
                .iter()
                .filter(|(_, rp)| !rp.is_dead && rp.dimension == active_dim)
                .map(|(&id, rp)| {
                    (
                        id,
                        Vec3::new(
                            rp.pos.x,
                            rp.pos.y - crate::features::physics::STANDING_EYE_OFFSET,
                            rp.pos.z,
                        ),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    for (id, feet_pos) in remote_ids {
        let light = app.sample_entity_light((1u64 << 60) | id as u64, feet_pos, 0.6, LIGHT_DT);
        let resolved_skin = skin_cache.resolve(queue, app.remote_player_skins.get(&id));
        if let Some(rp) = app
            .net_client
            .as_ref()
            .and_then(|c| c.remote_players.get(&id))
        {
            let hurt = if rp.hurt_timer > 0.0 { 0.65 } else { 0.0 };
            append_player_with_skin_lit(
                batch,
                feet_pos,
                rp.yaw,
                rp.pitch,
                rp.walk_phase,
                0.0,
                rp.is_sneaking,
                hurt,
                rp.held_item,
                rp.offhand_item,
                &rp.armor,
                resolved_skin,
                cam.position,
                daylight,
                brightness,
                light,
            );
        }
    }

    if !is_occluded {
        for mob_idx in 0..app.mob_manager.mobs.len() {
            let (id, pos, yaw, walk, hurt_timer, h, is_npc, skin_hash) = {
                let m = &app.mob_manager.mobs[mob_idx];
                (
                    m.id,
                    m.pos,
                    m.yaw,
                    m.walk_phase,
                    m.hurt_timer,
                    (m.kind.height() * 0.5).min(0.8),
                    m.is_humanoid_npc(),
                    m.skin_hash,
                )
            };
            let light = app.sample_entity_light((2u64 << 60) | id as u64, pos, h, LIGHT_DT);
            if is_npc {
                let hurt = if hurt_timer > 0.0 { 0.65 } else { 0.0 };
                let skin = skin_hash.and_then(|hash| app.npc_skins.get(&hash));
                let resolved_skin = skin_cache.resolve(queue, skin);
                append_player_with_skin_lit(
                    batch,
                    pos,
                    yaw,
                    0.0,
                    walk,
                    0.0,
                    false,
                    hurt,
                    None,
                    None,
                    &[None, None, None, None],
                    resolved_skin,
                    cam.position,
                    daylight,
                    brightness,
                    light,
                );
            } else {
                append_mob_lit(
                    batch,
                    &app.mob_manager.mobs[mob_idx],
                    cam.position,
                    daylight,
                    brightness,
                    light,
                );
            }
        }
        for tnt_idx in 0..app.world.primed_tnts.len() {
            let pos = app.world.primed_tnts[tnt_idx].pos;
            let light = app.sample_entity_light((5u64 << 60) | tnt_idx as u64, pos, 0.5, LIGHT_DT);
            append_tnt_lit(
                batch,
                &app.world.primed_tnts[tnt_idx],
                cam.position,
                daylight,
                brightness,
                light,
            );
        }
        let chest_max_dist_sq = (app.settings.render_distance as f32 * 16.0)
            .min(96.0)
            .powi(2);
        for &pos in &app.world.chest_positions {
            let d = Vec3::new(pos.x as f32 + 0.5, pos.y as f32 + 0.5, pos.z as f32 + 0.5)
                - cam.position;
            if d.length_sq() <= chest_max_dist_sq {
                let (sky_light, block_light) = app.world.sample_block_lights(pos);
                append_chest_lid(
                    batch,
                    pos,
                    app.world.chest_facing_yaw(pos),
                    app.world.chest_lid_angle(pos),
                    sky_light,
                    block_light,
                    cam.position,
                    daylight,
                    brightness,
                );
            }
        }
        for item_idx in 0..app.items.len() {
            let (id, pos) = {
                let item = &app.items[item_idx];
                (item.id, item.position)
            };
            let light = app.sample_entity_light((3u64 << 60) | id as u64, pos, 0.2, LIGHT_DT);
            append_dropped_item_3d_lit(batch, &app.items[item_idx], daylight, brightness, light);
        }
    }
    let a1_end = batch.indices.len() as u32;

    let a2_start = a1_end;
    if !is_occluded {
        if app.settings.particles {
            append_particles(batch, &app.particles.particles, cam);
        }
        if let Some(bobber) = &app.fishing_bobber {
            append_fishing_bobber(batch, bobber, cam);
        }
        let ent_lighting = app.settings.entity_lighting;
        for arrow_idx in 0..app.arrows.len() {
            let (arrow_id, arrow_pos) = {
                let a = &app.arrows[arrow_idx];
                (a.id, a.position)
            };
            let light = ent_lighting.then(|| {
                app.sample_entity_light((4u64 << 60) | arrow_id as u64, arrow_pos, 0.1, LIGHT_DT)
            });
            append_arrow_lit(batch, &app.arrows[arrow_idx], cam, daylight, brightness, light);
        }
    }
    let a2_end = batch.indices.len() as u32;

    let b1_start = a2_end;
    if !is_occluded {
        if app.settings.clouds && app.world.active_dimension == DimensionId::Overworld {
            append_clouds(
                batch,
                cam.position,
                app.total_time,
                daylight,
                fog_col,
                app.world.weather.rain_strength,
                app.world.weather.thunder_strength,
            );
        }
        for item in &app.items {
            append_item_shadow(batch, item, &app.world, daylight, brightness);
        }
        if let Some(target) = app.break_target {
            if app.break_progress > 0.0 {
                let (bmin, bmax) = crate::features::physics::block_bounds(&app.world, target);
                append_block_break_cracks_bounds(
                    batch,
                    bmin,
                    bmax,
                    app.break_progress,
                    daylight,
                    brightness,
                );
            }
        }
        for &(dim, pos, stage) in app.remote_break_progress.values() {
            if dim == app.world.active_dimension
                && stage > 0
                && (app.break_target != Some(pos) || app.break_progress <= 0.0)
            {
                let progress = ((stage.saturating_sub(1)) as f32 + 0.5) / 10.0;
                let (bmin, bmax) = crate::features::physics::block_bounds(&app.world, pos);
                append_block_break_cracks_bounds(batch, bmin, bmax, progress, daylight, brightness);
            }
        }
    }
    let b1_end = batch.indices.len() as u32;

    let b2_start = b1_end;
    if !is_occluded && app.world.active_dimension == DimensionId::Overworld {
        append_precipitation(batch, &app.world, cam, app.total_time);
        append_lightning_bolts(batch, &app.world.weather.active_lightning, cam);
    }
    let b2_end = batch.indices.len() as u32;

    let hand_start = b2_end;
    if !is_menu_backdrop && app.camera_perspective == CameraPerspective::FirstPerson {
        let hand_block = app.player.inventory.hotbar[app.player.selected_hotbar_slot as usize]
            .map(|s| s.block.to_u8());
        let offhand_block = app.player.inventory.offhand.as_ref().map(|s| s.block.to_u8());
        let speed = (app.horiz_velocity.length() + app.fly_velocity.length()).max(0.0);
        let swing = app.break_progress.max(app.hand_animation);
        append_hand_3d(batch, cam, hand_block, app.walk_phase, speed, swing, daylight, brightness);
        append_offhand_3d(
            batch,
            cam,
            offhand_block,
            app.walk_phase,
            speed,
            app.player.is_blocking,
            daylight,
            brightness,
        );
    }
    let hand_end = batch.indices.len() as u32;

    let mut portal_entities = [(0u32, 0u32); 2];
    for (p_idx, pv) in portal_views.iter().take(2).enumerate() {
        let p_start = batch.indices.len() as u32;
        for mob in &app.portal_mob_manager.mobs {
            if mob.is_humanoid_npc() {
                let hurt = if mob.hurt_timer > 0.0 { 0.65 } else { 0.0 };
                let skin = mob.skin_hash.and_then(|hash| app.npc_skins.get(&hash));
                let resolved_skin = skin_cache.resolve(queue, skin);
                append_player_with_skin_lit(
                    batch,
                    mob.pos,
                    mob.yaw,
                    0.0,
                    mob.walk_phase,
                    0.0,
                    false,
                    hurt,
                    None,
                    None,
                    &[None, None, None, None],
                    resolved_skin,
                    pv.virtual_camera_pos,
                    pv.dst_daylight,
                    brightness,
                    DEFAULT_ENTITY_LIGHT,
                );
            } else {
                append_mob(batch, mob, pv.virtual_camera_pos, pv.dst_daylight, brightness);
            }
        }
        if let Some(client) = &app.net_client {
            for (&id, rp) in &client.remote_players {
                if !rp.is_dead && rp.dimension != active_dim {
                    let feet_pos = Vec3::new(
                        rp.pos.x,
                        rp.pos.y - crate::features::physics::STANDING_EYE_OFFSET,
                        rp.pos.z,
                    );
                    let hurt = if rp.hurt_timer > 0.0 { 0.65 } else { 0.0 };
                    let resolved_skin = skin_cache.resolve(queue, app.remote_player_skins.get(&id));
                    append_player_with_skin_lit(
                        batch,
                        feet_pos,
                        rp.yaw,
                        rp.pitch,
                        rp.walk_phase,
                        0.0,
                        rp.is_sneaking,
                        hurt,
                        rp.held_item,
                        rp.offhand_item,
                        &rp.armor,
                        resolved_skin,
                        pv.virtual_camera_pos,
                        pv.dst_daylight,
                        brightness,
                        DEFAULT_ENTITY_LIGHT,
                    );
                }
            }
        }
        let p_end = batch.indices.len() as u32;
        portal_entities[p_idx] = (p_start, p_end);
    }

    EntityPassRanges {
        opaque_fog: (a1_start, a1_end),
        opaque_nofog: (a2_start, a2_end),
        blend_fog: (b1_start, b1_end),
        blend_nofog: (b2_start, b2_end),
        hand: (hand_start, hand_end),
        portal_entities,
    }
}
