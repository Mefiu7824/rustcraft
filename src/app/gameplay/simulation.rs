//! Kliencki tick animacji i interpolacji encji, cząsteczek, animacji skrzyń oraz metryk profilera.
//! Cała autorytatywna symulacja świata, pogody, mobów, TNT i pieców działa wyłącznie w `ServerCore`.

use crate::core::math::Vec3;
use crate::core::profiler::FrameProfiler;
use crate::gameplay::player::GameMode;

use super::super::{AppOutput, GameState, RustCraftApp};

impl RustCraftApp {
    pub(super) fn tick_world_and_entities(
        &mut self,
        dt: f32,
        ctrl_held: bool,
        collect_profiling: bool,
        cur_profiler: &mut FrameProfiler,
        out: &mut AppOutput,
    ) -> f32 {
        let world_time_start = collect_profiling.then(std::time::Instant::now);
        let world_update_start = collect_profiling.then(std::time::Instant::now);

        self.world.tick_client_time(dt);
        self.world.weather.tick_client_visuals(dt);
        self.world.update_with_simulation_centers(
            self.camera.position,
            self.settings.render_distance,
            &[],
        );
        self.world.update_portal_streaming(self.camera.position);
        if self.settings.particles && !self.world.portals.is_empty() {
            let dim = self.world.active_dimension;
            for link in &self.world.portals {
                let frame = link.frame_for(dim);
                if (frame.center() - self.camera.position).length_sq() <= 24.0 * 24.0 {
                    self.particles
                        .spawn_portal_rim(frame.quad_corners(), self.total_time);
                }
            }
        }
        let world_io_dur = world_update_start.map(|t| t.elapsed()).unwrap_or_default();

        let hand_speed = if self.fly_mode {
            self.fly_velocity.length()
        } else {
            self.horiz_velocity.length()
        };
        if hand_speed > 0.05 {
            self.walk_phase += dt * (5.0 + hand_speed * 0.9);
        }
        self.world.update_chest_animations(dt, None);
        if let Some(w_start) = world_time_start {
            cur_profiler.tick_world_ms =
                w_start.elapsed().saturating_sub(world_io_dur).as_secs_f32() * 1000.0;
        }

        let mobs_start = collect_profiling.then(std::time::Instant::now);
        let is_creative = self.player.gamemode == GameMode::Creative;
        let mut discovered_mob = false;
        for mob in &self.mob_manager.mobs {
            if !mob.is_dead && (mob.pos - self.camera.position).length_sq() <= 24.0 * 24.0 {
                discovered_mob |= self.achievements.record_mob_seen(mob.kind);
            }
        }
        if discovered_mob {
            self.persist_achievement_progress();
        }
        self.mob_manager.tick_network_interpolation(dt);
        self.portal_mob_manager.tick_network_interpolation(dt);
        if let Some(m_start) = mobs_start {
            cur_profiler.tick_mobs_ms = m_start.elapsed().as_secs_f32() * 1000.0;
        }

        let items_start = collect_profiling.then(std::time::Instant::now);
        if self.player.is_dead() {
            self.announce_player_death();
            self.state = GameState::DeathScreen;
            out.request_release_mouse = true;
            self.death_hovered_btn = Some(0);
            self.horiz_velocity = Vec3::zero();
            self.fly_velocity = Vec3::zero();
            self.request_rumble(1.0, 0.9, 500);
            crate::log_info!("PLAYER", "Player died! Transitioning to death screen");
        }

        self.tick_items_arrows_and_bobber(dt, is_creative, ctrl_held);
        self.tick_remote_eating_effects(dt);
        self.world.pending_explosions.clear();
        self.particles.update(dt);

        if let Some(i_start) = items_start {
            cur_profiler.tick_entities_ms = i_start.elapsed().as_secs_f32() * 1000.0;
        }
        if collect_profiling {
            cur_profiler.world_io_ms = world_io_dur.as_secs_f32() * 1000.0;
            if crate::platform::capabilities().uses_hardware_gxm {
                cur_profiler.world_gen_ms = cur_profiler.world_io_ms;
                cur_profiler.world_mesh_ms = 0.0;
            } else {
                cur_profiler.world_mesh_ms = cur_profiler.world_io_ms * 0.72;
                cur_profiler.world_gen_ms = cur_profiler.world_io_ms * 0.28;
            }
            cur_profiler.tick_ms = cur_profiler.tick_physics_ms
                + cur_profiler.tick_world_ms
                + cur_profiler.tick_mobs_ms
                + cur_profiler.tick_entities_ms;
        }

        hand_speed
    }

    fn tick_remote_eating_effects(&mut self, dt: f32) {
        let Some(client) = &mut self.net_client else {
            return;
        };
        let active_dim = self.world.active_dimension.to_u8();
        let cam_pos = self.camera.position;
        let mut triggers = Vec::new();
        for (&pid, rp) in &mut client.remote_players {
            if rp.is_dead || rp.dimension != active_dim {
                continue;
            }
            let Some(food) = rp.eating_food else {
                continue;
            };
            rp.eating_fx_timer -= dt;
            if rp.eating_fx_timer <= 0.0 {
                rp.eating_fx_timer = super::interact::EAT_CHEW_INTERVAL_SECS;
                let cp = rp.pitch.cos();
                let forward = Vec3::new(rp.yaw.cos() * cp, rp.pitch.sin(), rp.yaw.sin() * cp);
                let mouth_pos = rp.pos + forward * 0.32 - Vec3::new(0.0, 0.14, 0.0);
                if (mouth_pos - cam_pos).length_sq() <= 24.0 * 24.0 {
                    triggers.push((mouth_pos, forward, food, pid as u64));
                }
            }
        }
        let seed_base = (self.total_time * 1000.0) as u64;
        for (mouth_pos, forward, food, pid) in triggers {
            self.play_world_sound_varied(crate::audio::SoundId::PlayerEat, mouth_pos, 0.72);
            if self.settings.particles {
                let palette = crate::features::entities::sample_food_crumb_palette(
                    &self.renderer.textures,
                    food,
                );
                self.particles
                    .spawn_food_crumbs(mouth_pos, forward, &palette, seed_base ^ pid);
            }
        }
    }
}
