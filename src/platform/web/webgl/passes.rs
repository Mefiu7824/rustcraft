//! WebGL2 3D rendering passes: terrain, seamless stencil portals, entities, post-FX, and HUD.

#[cfg(target_arch = "wasm32")]
use web_sys::{WebGl2RenderingContext as GL, WebGlProgram};

#[cfg(target_arch = "wasm32")]
use crate::app::{CameraPerspective, GameState, RustCraftApp};
#[cfg(target_arch = "wasm32")]
use crate::core::math::{Mat4, Vec3};
#[cfg(target_arch = "wasm32")]
use crate::features::blocks::BlockId;
#[cfg(target_arch = "wasm32")]
use crate::features::entities::mob::Mob;
#[cfg(target_arch = "wasm32")]
use crate::features::meshing::NUM_SUBCHUNKS;
#[cfg(target_arch = "wasm32")]
use crate::features::rendering::gpu_batch::{
    append_arrows, append_block_break_cracks_bounds, append_chest_lid, append_clouds,
    append_dropped_item_3d, append_dropped_item_3d_lit, append_fishing_bobber, append_hand_3d,
    append_item_shadow, append_lightning_bolts, append_mob, append_mob_lit, append_offhand_3d,
    append_particles, append_player_model, append_player_model_lit, append_precipitation,
    append_remote_player, append_remote_player_lit, append_tnt, append_tnt_lit,
};
#[cfg(target_arch = "wasm32")]
use crate::features::world::{DimensionId, PortalRenderView};

#[cfg(target_arch = "wasm32")]
use super::chunks::{chunk_dist_sq, WebGlChunkGpu};
#[cfg(target_arch = "wasm32")]
use super::textures;
#[cfg(target_arch = "wasm32")]
use super::{TerrainLocs, WebGl2Renderer};

#[cfg(target_arch = "wasm32")]
impl WebGl2Renderer {
    pub(super) fn render_3d_scene_and_hud(&mut self, app: &mut RustCraftApp, rgba_scratch: &mut [u8]) {
        let is_menu_backdrop = !matches!(app.state, GameState::Playing);
        let cam = if is_menu_backdrop {
            app.camera.clone()
        } else {
            app.last_effective_camera.clone()
        };

        let aspect = self.width as f32 / self.height as f32;
        let proj = app.camera.projection_matrix(aspect);
        let view_proj = proj.mul(&cam.view_matrix());
        let inv_view_proj = view_proj.sky_ray_matrix();

        let is_occluded = app.world.is_view_fully_occluded(cam.position, cam.yaw, cam.pitch);
        let (visible, visible_tris, culled_tris) = self.chunks.sync_world_chunks(
            &self.gl,
            &mut app.world,
            cam.position,
            &view_proj,
            app.total_time,
            is_occluded,
        );

        let portal_views = app
            .renderer
            .collect_portal_views(&app.world, &cam, &proj, &view_proj);
        let portal_visible = if !portal_views.is_empty() {
            self.chunks
                .sync_portal_chunks(&self.gl, &mut app.world, &portal_views, app.total_time)
        } else {
            Vec::new()
        };

        let (sky_top, sky_bottom, fog_col) = app.world.sky_colors();
        let daylight = app.world.sunlight_factor();
        let sun_dir = app.world.sun_direction();
        let moon_dir = -sun_dir;
        let is_rether = app.world.active_dimension == DimensionId::Rether;
        let fog_enabled = app.settings.fog;
        let max_fog = if fog_enabled {
            (app.settings.render_distance as f32 * 16.0).max(32.0)
        } else {
            0.0
        };
        let chunk_anim = app.settings.chunk_anim;
        let brightness = app.settings.brightness;

        self.gl.color_mask(true, true, true, true);
        self.gl.depth_mask(true);
        self.gl.stencil_mask(0xFF);
        self.gl.clear_color(fog_col[0], fog_col[1], fog_col[2], 1.0);
        self.gl.clear_depth(1.0);
        self.gl.clear_stencil(0);
        self.gl
            .clear(GL::COLOR_BUFFER_BIT | GL::DEPTH_BUFFER_BIT | GL::STENCIL_BUFFER_BIT);
        self.gl.front_face(GL::CCW);
        self.gl.cull_face(GL::BACK);
        self.gl.disable(GL::STENCIL_TEST);

        let mut draw_calls = 0u32;
        let mut total_tris = visible_tris;

        draw_calls += self.draw_dimension_passes(
            false,
            &visible,
            &view_proj,
            &inv_view_proj,
            cam.position,
            sky_top,
            sky_bottom,
            fog_col,
            sun_dir,
            moon_dir,
            daylight,
            brightness,
            max_fog,
            fog_enabled,
            is_rether,
            chunk_anim,
            app.total_time,
            [0.0, 0.0, 0.0, 1.0],
            is_occluded,
        );

        if !portal_views.is_empty() {
            draw_calls += self.draw_portal_passes(
                &view_proj,
                &portal_views,
                &portal_visible,
                &app.portal_mob_manager.mobs,
                sun_dir,
                moon_dir,
                brightness,
                max_fog,
                fog_enabled,
                chunk_anim,
                app.settings.portal_fx,
                app.total_time,
            );
        }

        let (ent_dc, ent_tris) = self.draw_entities_and_hand(
            app,
            &cam,
            &view_proj,
            is_menu_backdrop,
            is_occluded,
            daylight,
            brightness,
            fog_enabled,
            max_fog,
            fog_col,
        );
        draw_calls += ent_dc;
        total_tris += ent_tris;

        if !is_menu_backdrop {
            self.draw_postfx_and_biome(app);
        } else {
            self.draw_biome_tint(app.biome_filter_tint);
        }

        textures::upload_hud_texture(
            &self.gl,
            &self.hud_tex,
            app.pixel_buffer(),
            self.width,
            self.height,
            false,
            rgba_scratch,
        );
        self.gl.disable(GL::DEPTH_TEST);
        self.gl.disable(GL::STENCIL_TEST);
        self.gl.disable(GL::CULL_FACE);
        self.gl.enable(GL::BLEND);
        self.gl.blend_func(GL::ONE, GL::ONE_MINUS_SRC_ALPHA);
        self.draw_hud_quad();
        self.gl.disable(GL::BLEND);

        let loaded_count = self.chunks.active.len();
        let vis_count = visible.len();
        app.renderer.set_frame_telemetry(
            draw_calls,
            total_tris,
            culled_tris,
            (vis_count * NUM_SUBCHUNKS) as u32,
            (loaded_count.saturating_sub(vis_count) * NUM_SUBCHUNKS) as u32,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_dimension_passes(
        &self,
        portal_dim: bool,
        keys: &[(i32, i32)],
        view_proj: &Mat4,
        inv_view_proj: &Mat4,
        cam_pos: Vec3,
        sky_top: [f32; 3],
        sky_bottom: [f32; 3],
        fog_col: [f32; 3],
        sun_dir: Vec3,
        moon_dir: Vec3,
        daylight: f32,
        brightness: f32,
        max_fog: f32,
        fog_enabled: bool,
        is_rether: bool,
        chunk_anim: bool,
        total_time: f32,
        clip_plane: [f32; 4],
        skip_sky: bool,
    ) -> u32 {
        let mut draw_calls = 0u32;
        let chunk_map = if portal_dim { &self.chunks.portal } else { &self.chunks.active };

        self.gl.active_texture(GL::TEXTURE0);
        self.gl.bind_texture(GL::TEXTURE_2D_ARRAY, Some(&self.atlas_tex));

        self.gl.enable(GL::DEPTH_TEST);
        self.gl.depth_func(GL::LESS);
        self.gl.depth_mask(true);
        self.gl.enable(GL::CULL_FACE);
        self.gl.disable(GL::BLEND);
        draw_calls += self.draw_terrain_pass(
            &self.terrain_opaque, 0, chunk_map, keys, portal_dim, false, view_proj,
            cam_pos, sky_bottom, fog_col, daylight, brightness, max_fog, fog_enabled, chunk_anim, total_time, clip_plane,
        );
        draw_calls += self.draw_terrain_pass(
            &self.terrain_cutout, 1, chunk_map, keys, portal_dim, false, view_proj,
            cam_pos, sky_bottom, fog_col, daylight, brightness, max_fog, fog_enabled, chunk_anim, total_time, clip_plane,
        );

        if !skip_sky {
            self.gl.disable(GL::CULL_FACE);
            self.gl.depth_func(GL::LEQUAL);
            self.gl.depth_mask(false);
            self.gl.use_program(Some(&self.sky_prog));
            self.gl.uniform_matrix4fv_with_f32_array(self.sky_inv_vp.as_ref(), false, &inv_view_proj.m);
            self.gl.uniform4f(self.sky_top.as_ref(), sky_top[0], sky_top[1], sky_top[2], daylight);
            self.gl.uniform4f(self.sky_bot.as_ref(), sky_bottom[0], sky_bottom[1], sky_bottom[2], if is_rether { 1.0 } else { 0.0 });
            self.gl.uniform3f(self.sky_sun.as_ref(), sun_dir.x, sun_dir.y, sun_dir.z);
            self.gl.uniform3f(self.sky_moon.as_ref(), moon_dir.x, moon_dir.y, moon_dir.z);
            self.gl.bind_vertex_array(Some(&self.fullscreen_vao));
            self.gl.draw_arrays(GL::TRIANGLES, 0, 3);
            draw_calls += 1;
        }

        self.gl.disable(GL::CULL_FACE);
        self.gl.depth_func(GL::LEQUAL);
        self.gl.depth_mask(false);
        self.gl.enable(GL::BLEND);
        self.gl.blend_func(GL::SRC_ALPHA, GL::ONE_MINUS_SRC_ALPHA);
        draw_calls += self.draw_terrain_pass(
            &self.terrain_trans, 2, chunk_map, keys, portal_dim, true, view_proj,
            cam_pos, sky_bottom, fog_col, daylight, brightness, max_fog, fog_enabled, chunk_anim, total_time, clip_plane,
        );
        self.gl.disable(GL::BLEND);
        self.gl.depth_mask(true);
        draw_calls
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_terrain_pass(
        &self,
        prog_and_locs: &(WebGlProgram, TerrainLocs),
        pass_kind: u8,
        chunk_map: &std::collections::HashMap<(i32, i32), WebGlChunkGpu>,
        keys: &[(i32, i32)],
        portal_dim: bool,
        reverse: bool,
        view_proj: &Mat4,
        cam_pos: Vec3,
        sky_bottom: [f32; 3],
        fog_col: [f32; 3],
        daylight: f32,
        brightness: f32,
        max_fog: f32,
        fog_enabled: bool,
        chunk_anim: bool,
        total_time: f32,
        clip_plane: [f32; 4],
    ) -> u32 {
        let (prog, locs) = prog_and_locs;
        self.gl.use_program(Some(prog));
        self.gl.uniform_matrix4fv_with_f32_array(locs.view_proj.as_ref(), false, &view_proj.m);
        self.gl.uniform3f(locs.sky_bot.as_ref(), sky_bottom[0], sky_bottom[1], sky_bottom[2]);
        self.gl.uniform1f(locs.daylight.as_ref(), daylight);
        self.gl.uniform1f(locs.brightness.as_ref(), brightness);
        self.gl.uniform1i(locs.textures.as_ref(), 0);
        self.gl.uniform4f(locs.camera_fog.as_ref(), cam_pos.x, cam_pos.y, cam_pos.z, max_fog);
        self.gl.uniform4f(locs.fog_color.as_ref(), fog_col[0], fog_col[1], fog_col[2], if fog_enabled { 1.0 } else { 0.0 });
        self.gl.uniform4f(locs.clip_plane.as_ref(), clip_plane[0], clip_plane[1], clip_plane[2], clip_plane[3]);

        let mut dc = 0u32;
        let iter: Box<dyn Iterator<Item = &(i32, i32)>> = if reverse {
            Box::new(keys.iter().rev())
        } else {
            Box::new(keys.iter())
        };
        for key in iter {
            if let Some(chunk) = chunk_map.get(key) {
                let y_off = self.chunks.spawn_y_offset(portal_dim, chunk_anim, total_time, key);
                self.gl.uniform1f(locs.y_offset.as_ref(), y_off);
                chunk.draw_pass(&self.gl, pass_kind);
                dc += 1;
            }
        }
        dc
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_portal_passes(
        &mut self,
        main_view_proj: &Mat4,
        portal_views: &[PortalRenderView],
        portal_visible: &[(i32, i32)],
        portal_mobs: &[Mob],
        sun_dir: Vec3,
        moon_dir: Vec3,
        brightness: f32,
        max_fog: f32,
        fog_enabled: bool,
        chunk_anim: bool,
        portal_fx: bool,
        total_time: f32,
    ) -> u32 {
        let mut draw_calls = 0u32;
        self.gl.enable(GL::STENCIL_TEST);

        for (idx, pv) in portal_views.iter().take(2).enumerate() {
            let stencil_ref = (idx + 1) as i32;
            let m = &pv.virtual_view_proj;
            let vp = Mat4 {
                m: [
                    m[0][0], m[0][1], m[0][2], m[0][3], m[1][0], m[1][1], m[1][2], m[1][3],
                    m[2][0], m[2][1], m[2][2], m[2][3], m[3][0], m[3][1], m[3][2], m[3][3],
                ],
            };
            let inv_vp = vp.sky_ray_matrix();

            let q = pv.quad_verts;
            let quad_verts: [[f32; 3]; 6] = [
                [q[0].x, q[0].y, q[0].z], [q[1].x, q[1].y, q[1].z], [q[2].x, q[2].y, q[2].z],
                [q[0].x, q[0].y, q[0].z], [q[2].x, q[2].y, q[2].z], [q[3].x, q[3].y, q[3].z],
            ];
            self.gl.bind_buffer(GL::ARRAY_BUFFER, Some(&self.portal_vbo));
            self.gl.buffer_sub_data_with_i32_and_u8_array(GL::ARRAY_BUFFER, 0, bytemuck::cast_slice(&quad_verts));

            self.gl.color_mask(false, false, false, false);
            self.gl.depth_mask(false);
            self.gl.enable(GL::DEPTH_TEST);
            self.gl.depth_func(GL::LEQUAL);
            self.gl.disable(GL::CULL_FACE);
            self.gl.stencil_mask(0xFF);
            self.gl.stencil_func(GL::ALWAYS, stencil_ref, 0xFF);
            self.gl.stencil_op(GL::KEEP, GL::KEEP, GL::REPLACE);

            self.gl.use_program(Some(&self.portal_mask_prog));
            self.gl.uniform_matrix4fv_with_f32_array(self.portal_mask_vp.as_ref(), false, &main_view_proj.m);
            self.gl.bind_vertex_array(Some(&self.portal_vao));
            self.gl.draw_arrays(GL::TRIANGLES, 0, 6);

            self.gl.stencil_mask(0x00);
            self.gl.stencil_func(GL::EQUAL, stencil_ref, 0xFF);
            self.gl.stencil_op(GL::KEEP, GL::KEEP, GL::KEEP);
            self.gl.depth_mask(true);
            self.gl.depth_func(GL::ALWAYS);
            self.gl.use_program(Some(&self.portal_depth_clear_prog));
            self.gl.bind_vertex_array(Some(&self.fullscreen_vao));
            self.gl.draw_arrays(GL::TRIANGLES, 0, 3);

            self.gl.color_mask(true, true, true, true);
            let mut p_vis: Vec<(i32, i32)> = portal_visible.to_vec();
            p_vis.sort_by(|&(ax, az), &(bx, bz)| {
                chunk_dist_sq(ax, az, pv.virtual_camera_pos.x, pv.virtual_camera_pos.z)
                    .total_cmp(&chunk_dist_sq(bx, bz, pv.virtual_camera_pos.x, pv.virtual_camera_pos.z))
            });

            draw_calls += 2 + self.draw_dimension_passes(
                true, &p_vis, &vp, &inv_vp, pv.virtual_camera_pos,
                pv.dst_sky_colors.0, pv.dst_sky_colors.1, pv.dst_sky_colors.2,
                sun_dir, moon_dir, pv.dst_daylight, brightness, max_fog, fog_enabled,
                pv.dst_is_rether, chunk_anim, total_time, pv.clip_plane, false,
            );

            if !portal_mobs.is_empty() {
                let cp = pv.clip_plane;
                let mut candidates: Vec<(f32, usize)> = portal_mobs
                    .iter()
                    .enumerate()
                    .filter_map(|(mob_idx, mob)| {
                        if mob.is_dead {
                            return None;
                        }
                        let center = mob.center_pos();
                        let dist_sq = (center - pv.virtual_camera_pos).length_sq();
                        if dist_sq > 40.0 * 40.0 {
                            return None;
                        }
                        let plane_d =
                            center.x * cp[0] + center.y * cp[1] + center.z * cp[2] + cp[3];
                        if plane_d < -1.2 {
                            return None;
                        }
                        Some((dist_sq, mob_idx))
                    })
                    .collect();
                candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
                if !candidates.is_empty() {
                    self.entity_batch.clear();
                    for &(_, mob_idx) in candidates.iter().take(24) {
                        append_mob(
                            &mut self.entity_batch,
                            &portal_mobs[mob_idx],
                            pv.virtual_camera_pos,
                            pv.dst_daylight,
                            brightness,
                        );
                    }
                    let end = self.entity_batch.indices.len();
                    if end > 0 {
                        self.entity_drawer.upload(&self.gl, &self.entity_batch);
                        self.gl.use_program(Some(&self.entity_prog));
                        self.gl.active_texture(GL::TEXTURE0);
                        self.gl.bind_texture(GL::TEXTURE_2D_ARRAY, Some(&self.atlas_tex));
                        self.gl.uniform1i(self.ent_tex.as_ref(), 0);
                        self.gl.disable(GL::CULL_FACE);
                        self.gl
                            .uniform_matrix4fv_with_f32_array(self.ent_vp.as_ref(), false, &vp.m);
                        let _ = self.draw_entity_range(
                            0,
                            end,
                            true,
                            fog_enabled,
                            pv.virtual_camera_pos,
                            max_fog,
                            pv.dst_sky_colors.2,
                            &mut draw_calls,
                        );
                    }
                }
            }

            // Apply animated wobbly/jelly blur filter strictly inside the stenciled portal opening.
            if portal_fx {
                self.gl.active_texture(GL::TEXTURE0);
                self.gl
                    .bind_texture(GL::TEXTURE_2D, Some(&self.portal_copy_tex));
                self.gl.copy_tex_sub_image_2d(
                    GL::TEXTURE_2D,
                    0,
                    0,
                    0,
                    0,
                    0,
                    self.width as i32,
                    self.height as i32,
                );
                self.gl.disable(GL::DEPTH_TEST);
                self.gl.depth_mask(false);
                self.gl.disable(GL::BLEND);
                self.gl.disable(GL::CULL_FACE);
                self.gl.use_program(Some(&self.portal_jelly_prog));
                self.gl.uniform1i(self.portal_jelly_tex_loc.as_ref(), 0);
                self.gl.uniform4f(
                    self.portal_jelly_params_loc.as_ref(),
                    total_time,
                    self.width as f32,
                    self.height as f32,
                    if pv.dst_is_rether { 1.0 } else { 0.0 },
                );
                self.gl.bind_vertex_array(Some(&self.fullscreen_vao));
                self.gl.draw_arrays(GL::TRIANGLES, 0, 3);
                self.gl.enable(GL::DEPTH_TEST);
                draw_calls += 1;
            }

            // DLACZEGO: Restore portal quad depth so subsequent overworld/main-dimension entities
            // behind the portal plane fail the depth test instead of shining through the portal.
            self.gl.color_mask(false, false, false, false);
            self.gl.depth_mask(true);
            self.gl.depth_func(GL::ALWAYS);
            self.gl.disable(GL::CULL_FACE);
            self.gl.use_program(Some(&self.portal_mask_prog));
            self.gl.uniform_matrix4fv_with_f32_array(
                self.portal_mask_vp.as_ref(),
                false,
                &main_view_proj.m,
            );
            self.gl.bind_vertex_array(Some(&self.portal_vao));
            self.gl.draw_arrays(GL::TRIANGLES, 0, 6);
            self.gl.color_mask(true, true, true, true);
            self.gl.depth_func(GL::LESS);
            draw_calls += 1;
        }

        self.gl.disable(GL::STENCIL_TEST);
        self.gl.stencil_mask(0xFF);
        draw_calls
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_entities_and_hand(
        &mut self,
        app: &mut RustCraftApp,
        cam: &crate::graphics::camera::Camera,
        view_proj: &Mat4,
        is_menu_backdrop: bool,
        is_occluded: bool,
        daylight: f32,
        brightness: f32,
        fog_enabled: bool,
        max_fog: f32,
        fog_col: [f32; 3],
    ) -> (u32, u32) {
        self.entity_batch.clear();
        const WEBGL_LIGHT_DT: f32 = 1.0 / 60.0;

        if !is_occluded && !is_menu_backdrop && app.camera_perspective != CameraPerspective::FirstPerson {
            let feet_pos = Vec3::new(app.camera.position.x, app.camera.position.y - app.current_eye_offset, app.camera.position.z);
            let held = app.player.inventory.hotbar[app.player.selected_hotbar_slot as usize].map(|s| s.block);
            let swing = app.break_progress.max(app.hand_animation);
            let hurt = if app.damage_tilt_timer > 0.0 { 0.65 } else { 0.0 };
            let light = app.sample_entity_light(0, feet_pos, 0.6, WEBGL_LIGHT_DT);
            append_player_model_lit(
                &mut self.entity_batch, feet_pos, app.camera.yaw, app.camera.pitch, app.walk_phase,
                swing, app.crouch_toggled, hurt, held, &app.player.inventory.armor, cam.position, daylight, brightness, light,
            );
        }
        let active_dim = app.world.active_dimension.to_u8();
        let remote_ids: Vec<(u32, Vec3)> = app
            .net_client
            .as_ref()
            .map(|c| {
                c.remote_players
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
            let light = app.sample_entity_light((1u64 << 60) | id as u64, feet_pos, 0.6, WEBGL_LIGHT_DT);
            if let Some(rp) = app.net_client.as_ref().and_then(|c| c.remote_players.get(&id)) {
                append_remote_player_lit(&mut self.entity_batch, rp, cam.position, daylight, brightness, light);
            }
        }
        if !is_occluded {
            for mob_idx in 0..app.mob_manager.mobs.len() {
                let (id, pos, h) = {
                    let m = &app.mob_manager.mobs[mob_idx];
                    (m.id, m.pos, (m.kind.height() * 0.5).min(0.8))
                };
                let light = app.sample_entity_light((2u64 << 60) | id as u64, pos, h, WEBGL_LIGHT_DT);
                append_mob_lit(&mut self.entity_batch, &app.mob_manager.mobs[mob_idx], cam.position, daylight, brightness, light);
            }
            for tnt_idx in 0..app.world.primed_tnts.len() {
                let pos = app.world.primed_tnts[tnt_idx].pos;
                let light = app.sample_entity_light((5u64 << 60) | tnt_idx as u64, pos, 0.5, WEBGL_LIGHT_DT);
                append_tnt_lit(&mut self.entity_batch, &app.world.primed_tnts[tnt_idx], cam.position, daylight, brightness, light);
            }
            let chest_max_dist_sq = 96.0_f32 * 96.0_f32;
            for &pos in &app.world.chest_positions {
                let d = Vec3::new(pos.x as f32 + 0.5, pos.y as f32 + 0.5, pos.z as f32 + 0.5) - cam.position;
                if d.length_sq() <= chest_max_dist_sq {
                    let (sky_light, block_light) = app.world.sample_block_lights(pos);
                    append_chest_lid(&mut self.entity_batch, pos, app.world.chest_facing_yaw(pos), app.world.chest_lid_angle(pos), sky_light, block_light, cam.position, daylight, brightness);
                }
            }
            for item_idx in 0..app.items.len() {
                let (id, pos) = {
                    let item = &app.items[item_idx];
                    (item.id, item.position)
                };
                let light = app.sample_entity_light((3u64 << 60) | id as u64, pos, 0.2, WEBGL_LIGHT_DT);
                append_dropped_item_3d_lit(&mut self.entity_batch, &app.items[item_idx], daylight, brightness, light);
            }
        }
        let a1_end = self.entity_batch.indices.len();

        let a2_start = a1_end;
        if !is_occluded {
            if app.settings.particles {
                append_particles(&mut self.entity_batch, &app.particles.particles, cam);
            }
            if let Some(bobber) = &app.fishing_bobber {
                append_fishing_bobber(&mut self.entity_batch, bobber, cam);
            }
            append_arrows(&mut self.entity_batch, &app.arrows, cam);
        }
        let a2_end = self.entity_batch.indices.len();

        let b1_start = a2_end;
        if !is_occluded {
            if app.settings.clouds && app.world.active_dimension == DimensionId::Overworld {
                append_clouds(&mut self.entity_batch, cam.position, app.total_time, daylight, fog_col, app.world.weather.rain_strength, app.world.weather.thunder_strength);
            }
            for item in &app.items {
                append_item_shadow(&mut self.entity_batch, item, &app.world, daylight, brightness);
            }
            if let Some(target) = app.break_target {
                let (bmin, bmax) = crate::features::physics::block_bounds(&app.world, target);
                append_block_break_cracks_bounds(&mut self.entity_batch, bmin, bmax, app.break_progress, daylight, brightness);
            }
            for &(dim, pos, stage) in app.remote_break_progress.values() {
                if dim == app.world.active_dimension
                    && stage > 0
                    && (app.break_target != Some(pos) || app.break_progress <= 0.0)
                {
                    let progress = ((stage.saturating_sub(1)) as f32 + 0.5) / 10.0;
                    let (bmin, bmax) = crate::features::physics::block_bounds(&app.world, pos);
                    append_block_break_cracks_bounds(&mut self.entity_batch, bmin, bmax, progress, daylight, brightness);
                }
            }
        }
        let b1_end = self.entity_batch.indices.len();

        let b2_start = b1_end;
        if !is_occluded && app.world.active_dimension == DimensionId::Overworld {
            append_precipitation(&mut self.entity_batch, &app.world, cam, app.total_time);
            append_lightning_bolts(&mut self.entity_batch, &app.world.weather.active_lightning, cam);
        }
        let b2_end = self.entity_batch.indices.len();

        let hand_start = b2_end;
        if !is_menu_backdrop && app.camera_perspective == CameraPerspective::FirstPerson {
            let hand_block = app.player.inventory.hotbar[app.player.selected_hotbar_slot as usize].map(|s| s.block.to_u8());
            let offhand_block = app.player.inventory.offhand.as_ref().map(|s| s.block.to_u8());
            let speed = (app.horiz_velocity.length() + app.fly_velocity.length()).max(0.0);
            let swing = app.break_progress.max(app.hand_animation);
            append_hand_3d(&mut self.entity_batch, cam, hand_block, app.walk_phase, speed, swing, daylight, brightness);
            append_offhand_3d(&mut self.entity_batch, cam, offhand_block, app.walk_phase, speed, app.player.is_blocking, daylight, brightness);
        }
        let hand_end = self.entity_batch.indices.len();

        if hand_end == 0 {
            return (0, 0);
        }

        self.entity_drawer.upload(&self.gl, &self.entity_batch);
        self.gl.use_program(Some(&self.entity_prog));
        self.gl.active_texture(GL::TEXTURE0);
        self.gl.bind_texture(GL::TEXTURE_2D_ARRAY, Some(&self.atlas_tex));
        self.gl.uniform1i(self.ent_tex.as_ref(), 0);
        self.gl.disable(GL::CULL_FACE);

        let mut dc = 0u32;
        let mut tris = 0u32;

        if b2_end > 0 {
            self.gl.uniform_matrix4fv_with_f32_array(self.ent_vp.as_ref(), false, &view_proj.m);
            tris += self.draw_entity_range(0, a1_end, true, fog_enabled, cam.position, max_fog, fog_col, &mut dc);
            tris += self.draw_entity_range(a2_start, a2_end, true, false, cam.position, 0.0, fog_col, &mut dc);
            tris += self.draw_entity_range(b1_start, b1_end, false, fog_enabled, cam.position, max_fog, fog_col, &mut dc);
            tris += self.draw_entity_range(b2_start, b2_end, false, false, cam.position, 0.0, fog_col, &mut dc);
        }

        if hand_end > hand_start {
            self.gl.depth_mask(true);
            self.gl.clear(GL::DEPTH_BUFFER_BIT);
            let aspect = self.width as f32 / self.height as f32;
            let hand_proj = Mat4::perspective(68.0_f32.to_radians(), aspect, 0.01, 20.0);
            let hand_vp = hand_proj.mul(&cam.view_matrix());
            self.gl.uniform_matrix4fv_with_f32_array(self.ent_vp.as_ref(), false, &hand_vp.m);
            tris += self.draw_entity_range(hand_start, hand_end, true, false, cam.position, 0.0, [0.0; 3], &mut dc);
        }

        (dc, tris)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_entity_range(
        &self,
        start: usize,
        end: usize,
        opaque: bool,
        fog: bool,
        cam_pos: Vec3,
        max_fog: f32,
        fog_col: [f32; 3],
        dc: &mut u32,
    ) -> u32 {
        if end <= start {
            return 0;
        }
        self.gl.enable(GL::DEPTH_TEST);
        if opaque {
            self.gl.depth_func(GL::LESS);
            self.gl.depth_mask(true);
            self.gl.disable(GL::BLEND);
        } else {
            self.gl.depth_func(GL::LEQUAL);
            self.gl.depth_mask(false);
            self.gl.enable(GL::BLEND);
            self.gl.blend_func(GL::SRC_ALPHA, GL::ONE_MINUS_SRC_ALPHA);
        }
        self.gl.uniform4f(self.ent_cam_fog.as_ref(), cam_pos.x, cam_pos.y, cam_pos.z, max_fog);
        self.gl.uniform4f(self.ent_fog_col.as_ref(), fog_col[0], fog_col[1], fog_col[2], if fog { 1.0 } else { 0.0 });
        *dc += 1;
        let t = self.entity_drawer.draw_range(&self.gl, start, end);
        self.gl.disable(GL::BLEND);
        self.gl.depth_mask(true);
        t
    }

    fn draw_postfx_and_biome(&self, app: &RustCraftApp) {
        let block_at_cam = app.world.get_block(app.camera.position.floor_to_ivec());
        let is_lava = block_at_cam == BlockId::Lava;
        let is_underwater = !is_lava
            && app.settings.underwater_fx
            && matches!(block_at_cam, BlockId::Water | BlockId::Kelp | BlockId::Seagrass);
        let is_burning = !is_lava && app.player.fire_timer > 0.0;

        self.gl.disable(GL::DEPTH_TEST);
        self.gl.disable(GL::CULL_FACE);

        if is_underwater || is_lava || is_burning {
            self.draw_postfx_quad(
                [if is_underwater { 1.0 } else { 0.0 }, if is_lava { 1.0 } else { 0.0 }, if is_burning { 1.0 } else { 0.0 }, app.total_time],
                [0.0, 0.0, self.width as f32, self.height as f32],
            );
        }

        self.draw_biome_tint(app.biome_filter_tint);

        let damage_alpha = if app.damage_tilt_timer > 0.0 {
            (app.damage_tilt_timer / 0.4) * 0.35
        } else {
            0.0
        };
        let low_hp = app.player.gamemode.takes_damage() && app.player.health <= 2.0 && app.player.health > 0.0;
        if damage_alpha > 0.001 || low_hp {
            self.draw_postfx_quad(
                [0.0, 0.0, 0.0, app.total_time],
                [damage_alpha, if low_hp { 1.0 } else { 0.0 }, self.width as f32, self.height as f32],
            );
        }
    }

    fn draw_postfx_quad(&self, p0: [f32; 4], p1: [f32; 4]) {
        self.gl.enable(GL::BLEND);
        self.gl.blend_func(GL::ONE, GL::ONE_MINUS_SRC_ALPHA);
        self.gl.use_program(Some(&self.postfx_prog));
        self.gl.uniform4f(self.postfx_p0.as_ref(), p0[0], p0[1], p0[2], p0[3]);
        self.gl.uniform4f(self.postfx_p1.as_ref(), p1[0], p1[1], p1[2], p1[3]);
        self.gl.bind_vertex_array(Some(&self.fullscreen_vao));
        self.gl.draw_arrays(GL::TRIANGLES, 0, 3);
        self.gl.disable(GL::BLEND);
    }

    fn draw_biome_tint(&self, tint: [f32; 3]) {
        if (tint[0] - 1.0).abs() < 0.003 && (tint[1] - 1.0).abs() < 0.003 && (tint[2] - 1.0).abs() < 0.003 {
            return;
        }
        self.gl.disable(GL::DEPTH_TEST);
        self.gl.disable(GL::CULL_FACE);
        self.gl.enable(GL::BLEND);
        self.gl.use_program(Some(&self.biome_prog));
        self.gl.bind_vertex_array(Some(&self.fullscreen_vao));

        if tint[0] < 0.997 || tint[1] < 0.997 || tint[2] < 0.997 {
            self.gl.blend_func(GL::DST_COLOR, GL::ZERO);
            self.gl.uniform4f(self.biome_col.as_ref(), tint[0].clamp(0.0, 1.0), tint[1].clamp(0.0, 1.0), tint[2].clamp(0.0, 1.0), 1.0);
            self.gl.draw_arrays(GL::TRIANGLES, 0, 3);
        }
        if tint[0] > 1.003 || tint[1] > 1.003 || tint[2] > 1.003 {
            self.gl.blend_func(GL::DST_COLOR, GL::ONE);
            self.gl.uniform4f(self.biome_col.as_ref(), (tint[0] - 1.0).clamp(0.0, 1.0), (tint[1] - 1.0).clamp(0.0, 1.0), (tint[2] - 1.0).clamp(0.0, 1.0), 1.0);
            self.gl.draw_arrays(GL::TRIANGLES, 0, 3);
        }
        self.gl.disable(GL::BLEND);
    }

    pub(super) fn draw_hud_quad(&self) {
        self.gl.use_program(Some(&self.hud_prog));
        self.gl.active_texture(GL::TEXTURE0);
        self.gl.bind_texture(GL::TEXTURE_2D, Some(&self.hud_tex));
        self.gl.uniform1i(self.hud_tex_loc.as_ref(), 0);
        self.gl.bind_vertex_array(Some(&self.fullscreen_vao));
        self.gl.draw_arrays(GL::TRIANGLES, 0, 3);
    }
}
