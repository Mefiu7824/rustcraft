//! Playing-state 3D scene rendering: projection, camera shake/perspective, terrain, entities, weather, and post-FX.
//! Mutates `renderer` framebuffer/projection cache and records terrain/clouds/entities timings in `FrameProfiler`.
//! Uses `capabilities().uses_hardware_gxm` to skip CPU 3D passes on PS Vita hardware GXM without platform `#[cfg]`.

use crate::core::math::{IVec3, Vec3};
use crate::core::profiler::FrameProfiler;
use crate::graphics::camera::Camera;
use crate::world::block::BlockId;

use super::super::{CameraPerspective, RustCraftApp};

impl RustCraftApp {
    #[inline]
    pub(crate) fn sample_entity_light(
        &mut self,
        key: u64,
        pos: Vec3,
        height_offset: f32,
        dt: f32,
    ) -> (f32, f32) {
        if !self.settings.entity_lighting {
            return crate::features::rendering::DEFAULT_ENTITY_LIGHT;
        }
        let target = crate::features::rendering::sample_entity_light_target(
            &self.world,
            pos,
            height_offset,
        );
        self.entity_light_cache.sample(key, target, dt, true)
    }

    pub(crate) fn render_chest_lids(
        &mut self,
        camera: &Camera,
        view_proj: &crate::core::math::Mat4,
    ) {
        let max_dist_sq = (self.settings.render_distance as f32 * 16.0)
            .min(96.0)
            .powi(2);
        let cam_pos = camera.position;
        for &pos in &self.world.chest_positions {
            let dx = pos.x as f32 + 0.5 - cam_pos.x;
            let dy = pos.y as f32 + 0.5 - cam_pos.y;
            let dz = pos.z as f32 + 0.5 - cam_pos.z;
            if dx * dx + dy * dy + dz * dz <= max_dist_sq {
                let yaw = self.world.chest_facing_yaw(pos);
                let lid_angle = self.world.chest_lid_angle(pos);
                let (sky_light, block_light) = self.world.sample_block_lights(pos);
                self.renderer.draw_chest_lid(
                    pos,
                    yaw,
                    lid_angle,
                    sky_light,
                    block_light,
                    camera,
                    view_proj,
                );
            }
        }
    }

    pub(super) fn render_playing_scene(
        &mut self,
        dt: f32,
        collect_profiling: bool,
        cur_profiler: &mut FrameProfiler,
    ) -> Camera {
        self.entity_light_cache.begin_frame();
        let aspect = self.width as f32 / self.height as f32;

        if (self.camera.fov_y - self.last_fov).abs() > 0.0001
            || (aspect - self.last_aspect).abs() > 0.0001
        {
            self.last_fov = self.camera.fov_y;
            self.last_aspect = aspect;
            self.proj_matrix = self.camera.projection_matrix(aspect);
        }

        let (shake_offset, roll) = if self.settings.damage_tilt && self.damage_tilt_timer > 0.0 {
            let progress = self.damage_tilt_timer / 0.4;
            let roll = (progress * std::f32::consts::PI).sin() * 0.14 * self.damage_tilt_dir;
            let sx = (self.total_time * 50.0).sin() * 0.08 * progress;
            let sy = (self.total_time * 60.0).cos() * 0.05 * progress;
            (self.camera.right_flat() * sx + Vec3::new(0.0, sy, 0.0), roll)
        } else {
            (Vec3::zero(), 0.0)
        };

        let mut effective_camera = match self.camera_perspective {
            CameraPerspective::FirstPerson => self.camera.clone(),
            CameraPerspective::ThirdPersonBack => {
                let eye_pos = self.camera.position;
                let forward = self.camera.forward();
                let actual_dist = self.world.raycast_camera_collision(eye_pos, -forward, 3.8);
                let mut cam = self.camera.clone();
                cam.position = eye_pos - forward * actual_dist;
                cam
            }
            CameraPerspective::ThirdPersonFront => {
                let eye_pos = self.camera.position;
                let forward = self.camera.forward();
                let actual_dist = self.world.raycast_camera_collision(eye_pos, forward, 3.8);
                let mut cam = self.camera.clone();
                cam.position = eye_pos + forward * actual_dist;
                cam.yaw = self.camera.yaw + std::f32::consts::PI;
                cam.pitch = -self.camera.pitch;
                cam
            }
        };
        effective_camera.position += shake_offset;
        effective_camera.position.y += self.camera_step_y_offset;
        effective_camera.roll += roll;
        self.last_effective_camera = effective_camera.clone();

        // DLACZEGO: W trybie direct_gpu_3d (PS Vita GXM / WebGL2) 3D renderuje bezposrednio backend GPU; color_buffer sluzy wylacznie jako warstwa HUD (alpha=0).
        if self.direct_gpu_3d {
            self.renderer.color_buffer.fill(0);
            let active_dim = self.world.active_dimension.to_u8();
            let view_proj = self.proj_matrix.mul(&effective_camera.view_matrix());
            if let Some(client) = &self.net_client {
                self.renderer.last_portal_views = if !self.world.portals.is_empty() && !client.remote_players.is_empty() {
                    self.renderer.collect_portal_views(
                        &self.world,
                        &effective_camera,
                        &self.proj_matrix,
                        &view_proj,
                    )
                } else {
                    Vec::new()
                };
                for rp in client.remote_players.values() {
                    if rp.is_dead || rp.dimension != active_dim {
                        continue;
                    }
                    let feet_pos = Vec3::new(
                        rp.pos.x,
                        rp.pos.y - crate::features::physics::STANDING_EYE_OFFSET,
                        rp.pos.z,
                    );
                    let tag_pos = feet_pos + Vec3::new(0.0, 2.22, 0.0);
                    let head_pos = feet_pos + Vec3::new(0.0, 1.65, 0.0);
                    let blocked = self.renderer.is_behind_portal(effective_camera.position, tag_pos)
                        || self.renderer.is_behind_portal(effective_camera.position, head_pos);
                    if !blocked {
                        let dist = (tag_pos - effective_camera.position).length();
                        let alpha = crate::features::rendering::software::nametag_distance_alpha(
                            dist,
                            self.server_nametag_distance,
                        );
                        let health_bar = self
                            .server_show_player_health
                            .then_some((rp.health, rp.max_health));
                        self.renderer.draw_floating_nametag_ex(
                            feet_pos,
                            &rp.nickname,
                            alpha,
                            health_bar,
                            &view_proj,
                        );
                    }
                }
            }
            for mob in &self.mob_manager.mobs {
                if mob.is_name_visible() {
                    if let Some(name) = &mob.custom_name {
                        let tag_h = if mob.is_humanoid_npc() {
                            2.22
                        } else {
                            mob.kind.height() + 0.35
                        };
                        self.renderer.draw_floating_lines(
                            mob.pos + Vec3::new(0.0, tag_h, 0.0),
                            std::slice::from_ref(name),
                            &view_proj,
                        );
                    }
                }
            }
            for holo in self.holograms.values() {
                if holo.dimension == active_dim {
                    self.renderer.draw_floating_lines(
                        Vec3::new(holo.x, holo.y, holo.z),
                        &holo.lines,
                        &view_proj,
                    );
                }
            }
            return effective_camera;
        }

        let view_proj = self.proj_matrix.mul(&effective_camera.view_matrix());
        let render_terrain_start = collect_profiling.then(std::time::Instant::now);
        self.renderer.fog_enabled = self.settings.fog;
        let active_dim = self.world.active_dimension.to_u8();
        let portal_players: Vec<&crate::features::net::RemotePlayer> = self
            .net_client
            .as_ref()
            .map(|c| {
                c.remote_players
                    .values()
                    .filter(|rp| !rp.is_dead && rp.dimension != active_dim)
                    .collect()
            })
            .unwrap_or_default();
        self.renderer.render_frame_with_portal_entities(
            &mut self.world,
            &effective_camera,
            &self.portal_mob_manager.mobs,
            &portal_players,
        );
        if let Some(t_start) = render_terrain_start {
            cur_profiler.render_terrain_ms = t_start.elapsed().as_secs_f32() * 1000.0;
        }

        let (overlay_cam, overlay_vp) = self
            .renderer
            .active_overlay_camera_and_vp(&effective_camera, &view_proj);
        let render_entities_start = collect_profiling.then(std::time::Instant::now);
        let is_occluded = self.world.is_view_fully_occluded(
            overlay_cam.position,
            overlay_cam.yaw,
            overlay_cam.pitch,
        );

        if !is_occluded {
            if self.camera_perspective != CameraPerspective::FirstPerson {
                let feet_pos = Vec3::new(
                    self.camera.position.x,
                    self.camera.position.y - self.current_eye_offset,
                    self.camera.position.z,
                );
                let held = self.player.inventory.hotbar[self.player.selected_hotbar_slot as usize]
                    .map(|s| s.block);
                let swing = self.break_progress.max(self.hand_animation);
                let hurt_tint = if self.damage_tilt_timer > 0.0 {
                    0.65
                } else {
                    0.0
                };
                let (sky, block) = self.sample_entity_light(0, feet_pos, 0.6, dt);
                self.renderer.set_entity_light(sky, block);
                self.renderer.draw_player_model_with_skin(
                    feet_pos,
                    self.camera.yaw,
                    self.camera.pitch,
                    self.walk_phase,
                    swing,
                    self.crouch_toggled,
                    hurt_tint,
                    None,
                    held,
                    &self.player.inventory.armor,
                    self.local_skin.as_ref(),
                    &overlay_cam,
                    &overlay_vp,
                );
                if let Some(off) = crate::features::rendering::compute_offhand_held_pose(
                    feet_pos,
                    self.camera.yaw,
                    self.walk_phase,
                    self.crouch_toggled,
                    self.player.inventory.offhand.map(|s| s.block),
                ) {
                    self.renderer.draw_item_3d_oriented(
                        off.block,
                        off.pos,
                        off.right,
                        off.up,
                        off.forward,
                        0.75,
                        &overlay_vp,
                    );
                }
                self.renderer.reset_entity_light();
            }

            let mob_count = self.mob_manager.mobs.len();
            for mob_idx in 0..mob_count {
                let (mob_id, mob_pos, mob_yaw, mob_walk, mob_hurt, mob_h, is_npc, skin_hash, custom_name) = {
                    let mob = &self.mob_manager.mobs[mob_idx];
                    (
                        mob.id,
                        mob.pos,
                        mob.yaw,
                        mob.walk_phase,
                        mob.hurt_timer,
                        mob.kind.height(),
                        mob.is_humanoid_npc(),
                        mob.skin_hash,
                        mob.is_name_visible().then(|| mob.custom_name.clone()).flatten(),
                    )
                };
                let (sky, block) = self.sample_entity_light(
                    (2u64 << 60) | mob_id as u64,
                    mob_pos,
                    (mob_h * 0.5).min(0.8),
                    dt,
                );
                self.renderer.set_entity_light(sky, block);
                if is_npc {
                    let hurt_tint = if mob_hurt > 0.0 { 0.65 } else { 0.0 };
                    let skin = skin_hash.and_then(|h| self.npc_skins.get(&h));
                    self.renderer.draw_player_model_with_skin(
                        mob_pos,
                        mob_yaw,
                        0.0,
                        mob_walk,
                        0.0,
                        false,
                        hurt_tint,
                        None,
                        None,
                        &[None, None, None, None],
                        skin,
                        &overlay_cam,
                        &overlay_vp,
                    );
                } else {
                    let mob = &self.mob_manager.mobs[mob_idx];
                    self.renderer.draw_mob(mob, &overlay_cam, &overlay_vp);
                }
                self.renderer.reset_entity_light();
                if let Some(name) = custom_name {
                    let tag_h = if is_npc { 2.22 } else { mob_h + 0.35 };
                    self.renderer.draw_floating_lines(
                        mob_pos + Vec3::new(0.0, tag_h, 0.0),
                        std::slice::from_ref(&name),
                        &overlay_vp,
                    );
                }
            }

            let tnt_count = self.world.primed_tnts.len();
            for tnt_idx in 0..tnt_count {
                let (tnt_pos, tnt_fuse) = {
                    let tnt = &self.world.primed_tnts[tnt_idx];
                    (tnt.pos, tnt.fuse)
                };
                let (sky, block) =
                    self.sample_entity_light((5u64 << 60) | tnt_idx as u64, tnt_pos, 0.5, dt);
                self.renderer.set_entity_light(sky, block);
                self.renderer
                    .draw_tnt_cube(tnt_pos, tnt_fuse, &overlay_cam, &overlay_vp);
                self.renderer.reset_entity_light();
            }

            self.render_chest_lids(&overlay_cam, &overlay_vp);

            if self.settings.clouds
                && self.world.active_dimension == crate::world::DimensionId::Overworld
            {
                let clouds_start = collect_profiling.then(std::time::Instant::now);
                self.renderer.draw_clouds(
                    overlay_cam.position,
                    &overlay_vp,
                    self.total_time,
                    self.world.weather.rain_strength,
                    self.world.weather.thunder_strength,
                );
                if let Some(c_start) = clouds_start {
                    cur_profiler.render_clouds_ms = c_start.elapsed().as_secs_f32() * 1000.0;
                }
            }

            let item_count = self.items.len();
            for item_idx in 0..item_count {
                let (item_id, item_pos, item_age, item_block) = {
                    let item = &self.items[item_idx];
                    (item.id, item.position, item.age, item.block)
                };
                let (sky, block) = self.sample_entity_light(
                    (3u64 << 60) | item_id as u64,
                    item_pos,
                    0.2,
                    dt,
                );
                self.renderer.set_entity_light(sky, block);

                let ipos_x = item_pos.x.floor() as i32;
                let ipos_z = item_pos.z.floor() as i32;
                let item_y = item_pos.y;
                for dy in 0..=3 {
                    let test_y = (item_y.floor() as i32) - dy;
                    let b = self.world.get_block(IVec3::new(ipos_x, test_y, ipos_z));
                    if b.is_solid() {
                        let top_y = test_y as f32 + 1.0 + 0.015;
                        if item_y >= top_y - 0.2 {
                            self.renderer
                                .draw_item_shadow(item_pos, top_y, &overlay_vp);
                            break;
                        }
                    }
                }

                let y_offset = (item_age * 3.0).sin() * 0.08;
                let mut pos = item_pos;
                pos.y += y_offset;
                let yaw = item_age * 2.5;
                self.renderer.draw_item_3d(item_block, pos, yaw, &overlay_vp);
                self.renderer.reset_entity_light();
            }

            if let Some(target) = self.break_target {
                if self.break_progress > 0.0 {
                    let (bmin, bmax) = crate::features::physics::block_bounds(&self.world, target);
                    self.renderer.draw_block_break_cracks_bounds(
                        bmin,
                        bmax,
                        self.break_progress,
                        &overlay_vp,
                    );
                }
            }
            for &(dim, pos, stage) in self.remote_break_progress.values() {
                if dim == self.world.active_dimension
                    && stage > 0
                    && (self.break_target != Some(pos) || self.break_progress <= 0.0)
                {
                    let progress = ((stage.saturating_sub(1)) as f32 + 0.5) / 10.0;
                    let (bmin, bmax) = crate::features::physics::block_bounds(&self.world, pos);
                    self.renderer
                        .draw_block_break_cracks_bounds(bmin, bmax, progress, &overlay_vp);
                }
            }

            if self.settings.particles {
                for p in &self.particles.particles {
                    self.renderer.draw_billboard(
                        p.pos,
                        p.size,
                        p.color,
                        &overlay_cam,
                        &overlay_vp,
                    );
                }
            }

            if let Some(bobber) = &self.fishing_bobber {
                let bob_color = if bobber.in_water && bobber.bite_timer <= 0.0 {
                    [1.0, 0.3, 0.1]
                } else {
                    [0.9, 0.15, 0.15]
                };
                self.renderer.draw_billboard(
                    bobber.pos,
                    0.16,
                    bob_color,
                    &overlay_cam,
                    &overlay_vp,
                );
                self.renderer.draw_billboard(
                    bobber.pos + Vec3::new(0.0, 0.08, 0.0),
                    0.10,
                    [0.95, 0.95, 0.95],
                    &overlay_cam,
                    &overlay_vp,
                );
            }

            let arrow_count = self.arrows.len();
            let arrow_daylight = self.world.sunlight_factor();
            for arrow_idx in 0..arrow_count {
                let (arrow_id, arrow_pos, arrow_vel) = {
                    let arrow = &self.arrows[arrow_idx];
                    (arrow.id, arrow.position, arrow.velocity)
                };
                let [lr, lg, lb] = if self.settings.entity_lighting {
                    let (sky, block) = self.sample_entity_light(
                        (4u64 << 60) | arrow_id as u64,
                        arrow_pos,
                        0.1,
                        dt,
                    );
                    crate::features::rendering::compute_entity_light_rgb(
                        1.0,
                        sky,
                        block,
                        arrow_daylight,
                        self.settings.brightness,
                    )
                } else {
                    [1.0, 1.0, 1.0]
                };
                let dir = if arrow_vel.length() > 0.001 {
                    arrow_vel.normalized()
                } else {
                    Vec3::new(0.0, -1.0, 0.0)
                };
                self.renderer.draw_billboard(
                    arrow_pos,
                    0.12,
                    [0.35 * lr, 0.35 * lg, 0.38 * lb],
                    &overlay_cam,
                    &overlay_vp,
                );
                self.renderer.draw_billboard(
                    arrow_pos - dir * 0.18,
                    0.09,
                    [0.65 * lr, 0.45 * lg, 0.25 * lb],
                    &overlay_cam,
                    &overlay_vp,
                );
                self.renderer.draw_billboard(
                    arrow_pos - dir * 0.36,
                    0.11,
                    [0.95 * lr, 0.95 * lg, 0.95 * lb],
                    &overlay_cam,
                    &overlay_vp,
                );
            }

            if self.world.active_dimension == crate::world::DimensionId::Overworld {
                self.renderer.draw_precipitation(
                    &self.world,
                    &overlay_cam,
                    &overlay_vp,
                    self.total_time,
                );
                self.renderer
                    .draw_lightning_bolts(&self.world.weather.active_lightning, &overlay_vp);
            }
        }

        let active_dim = self.world.active_dimension.to_u8();
        let remote_render_ids: Vec<(u32, Vec3)> = self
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
        for (id, feet_pos) in remote_render_ids {
            let (sky, block) =
                self.sample_entity_light((1u64 << 60) | id as u64, feet_pos, 0.6, dt);
            let tag_pos = feet_pos + Vec3::new(0.0, 2.22, 0.0);
            let head_pos = feet_pos + Vec3::new(0.0, 1.65, 0.0);
            let behind_portal = self.renderer.is_behind_portal(overlay_cam.position, tag_pos)
                || self.renderer.is_behind_portal(overlay_cam.position, head_pos);
            let nametag_alpha = if behind_portal {
                0.0
            } else {
                crate::features::rendering::software::nametag_distance_alpha(
                    (tag_pos - overlay_cam.position).length(),
                    self.server_nametag_distance,
                )
            };
            self.renderer.set_entity_light(sky, block);
            if let Some(rp) = self
                .net_client
                .as_ref()
                .and_then(|c| c.remote_players.get(&id))
            {
                let skin = self.remote_player_skins.get(&id);
                self.renderer.draw_remote_player_with_skin_and_tag(
                    rp,
                    skin,
                    nametag_alpha,
                    self.server_show_player_health,
                    &overlay_cam,
                    &overlay_vp,
                );
            }
            self.renderer.reset_entity_light();
        }

        if !self.holograms.is_empty() {
            let active_dim = self.world.active_dimension.to_u8();
            for holo in self.holograms.values() {
                if holo.dimension == active_dim {
                    self.renderer.draw_floating_lines(
                        Vec3::new(holo.x, holo.y, holo.z),
                        &holo.lines,
                        &overlay_vp,
                    );
                }
            }
        }

        let block_at_camera = self.world.get_block(self.camera.position.floor_to_ivec());
        if block_at_camera == BlockId::Lava {
            self.renderer.draw_lava_overlay(self.total_time);
        } else if self.settings.underwater_fx
            && matches!(
                block_at_camera,
                BlockId::Water | BlockId::Kelp | BlockId::Seagrass
            )
        {
            self.renderer.draw_underwater_overlay(self.total_time);
        }
        if self.player.fire_timer > 0.0 {
            self.renderer.draw_burning_fire_overlay(self.total_time);
        }

        self.renderer
            .apply_biome_color_filter(self.biome_filter_tint);

        if self.damage_tilt_timer > 0.0 {
            self.renderer
                .draw_damage_flash(self.damage_tilt_timer / 0.4);
        }
        if self.player.gamemode.is_survival_like()
            && self.player.health <= 2.0
            && self.player.health > 0.0
        {
            self.renderer.draw_low_health_vignette(self.total_time);
        }
        if let Some(e_start) = render_entities_start {
            cur_profiler.render_entities_ms = e_start.elapsed().as_secs_f32() * 1000.0;
        }

        overlay_cam
    }
}
