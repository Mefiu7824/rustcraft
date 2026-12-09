//! Player camera look, stance (fly/crouch/sprint/FOV), locomotion physics, and hotbar selection.
//! Mutates camera orientation/position, player velocities, collision state, and active hotbar slot.
//! Delegates biome/ambient probing and survival vitals to `vitals.rs`.

use crate::core::controls::Action;
use crate::core::math::Vec3;
use crate::gameplay::physics::{
    move_flying_player_with_collision, move_player_with_collision, player_touches_ladder,
    CROUCH_EYE_OFFSET, CROUCH_HEIGHT, FLY_SPEED, GRAVITY, JUMP_SPEED, PLAYER_HALF_WIDTH,
    SNEAK_SPEED, SPRINT_JUMP_BOOST, SPRINT_SPEED, STANDING_EYE_OFFSET, STANDING_HEIGHT,
    SWIM_SPEED, TERMINAL_VELOCITY, WALK_SPEED,
};
use crate::gameplay::player::GameMode;
use crate::world::block::BlockId;

use super::super::{AppOutput, CameraPerspective, InputState, RustCraftApp};

pub const DEFAULT_ZOOM_FACTOR: f32 = 3.5;
pub const MIN_ZOOM_FACTOR: f32 = 1.8;
pub const MAX_ZOOM_FACTOR: f32 = 8.0;

#[inline]
pub(crate) fn step_zoom_state(
    zoom_active: &mut bool,
    zoom_factor: &mut f32,
    held: bool,
    scroll_delta: f32,
    invert_scroll: bool,
) {
    if !held {
        *zoom_active = false;
        return;
    }
    if !*zoom_active {
        *zoom_active = true;
        *zoom_factor = DEFAULT_ZOOM_FACTOR;
    }
    if scroll_delta.abs() > 0.01 {
        let dir = if invert_scroll { -scroll_delta } else { scroll_delta }.signum();
        *zoom_factor = (*zoom_factor * 1.15f32.powf(dir)).clamp(MIN_ZOOM_FACTOR, MAX_ZOOM_FACTOR);
    }
}

#[inline]
pub(crate) fn zoom_sensitivity_scale(current_fov_rad: f32, base_fov_deg: f32) -> f32 {
    let base_rad = base_fov_deg.to_radians().max(0.1);
    (current_fov_rad / base_rad).clamp(0.12, 1.0)
}

impl RustCraftApp {
    pub(super) fn update_camera_and_stance(
        &mut self,
        dt: f32,
        input: &InputState,
        out: &mut AppOutput,
    ) -> (Vec3, bool, bool) {
        let any_click = input.mouse_left || input.mouse_right;
        if any_click && !input.is_mouse_captured && !self.chat.is_open {
            out.request_capture_mouse = true;
        }

        let look_x_dir = if self.settings.invert_z { -1.0 } else { 1.0 };
        let look_y_dir = if self.settings.invert_y { -1.0 } else { 1.0 };

        let zoom_held = !self.chat.is_open && self.controls.is_active(Action::Zoom);
        step_zoom_state(
            &mut self.zoom_active,
            &mut self.zoom_factor,
            zoom_held,
            input.scroll_delta,
            self.settings.invert_scroll,
        );
        let sens_scale = zoom_sensitivity_scale(self.camera.fov_y, self.settings.fov_deg);

        if input.is_mouse_captured && !self.chat.is_open {
            self.camera.rotate(
                input.mouse_dx * 0.0025 * look_x_dir * self.settings.mouse_sensitivity * sens_scale,
                -input.mouse_dy * 0.0025 * look_y_dir * self.settings.mouse_sensitivity * sens_scale,
            );
        }

        let gp_look_speed_x = 3.2 * self.settings.gamepad_sensitivity;
        let gp_look_speed_y = 2.8 * self.settings.gamepad_sensitivity;
        if (input.gp_right_stick_x.abs() > 0.0 || input.gp_right_stick_y.abs() > 0.0)
            && !self.chat.is_open
        {
            self.camera.rotate(
                input.gp_right_stick_x * gp_look_speed_x * dt * look_x_dir,
                input.gp_right_stick_y * gp_look_speed_y * dt * look_y_dir,
            );
        }

        let forward = self.camera.forward_flat();
        let right = self.camera.right_flat();
        let mut wish_dir = Vec3::zero();

        if !self.chat.is_open {
            if self.controls.is_active(Action::MoveForward) {
                wish_dir = wish_dir + forward;
            }
            if self.controls.is_active(Action::MoveBackward) {
                wish_dir = wish_dir - forward;
            }
            if self.controls.is_active(Action::StrafeLeft) {
                wish_dir = wish_dir - right;
            }
            if self.controls.is_active(Action::StrafeRight) {
                wish_dir = wish_dir + right;
            }
            if input.gp_left_stick_y.abs() > 0.0 || input.gp_left_stick_x.abs() > 0.0 {
                wish_dir =
                    wish_dir + forward * input.gp_left_stick_y + right * input.gp_left_stick_x;
            }
            if wish_dir.length_sq() > 1.0 {
                wish_dir = wish_dir.normalized();
            }
        }

        if self.jump_double_tap_timer > 0.0 {
            self.jump_double_tap_timer = (self.jump_double_tap_timer - dt).max(0.0);
        }

        if !self.chat.is_open
            && self.controls.is_just_pressed(Action::Jump)
            && self.can_fly()
        {
            if self.jump_double_tap_timer > 0.0 {
                self.fly_mode = !self.fly_mode;
                self.jump_double_tap_timer = 0.0;
                self.horiz_velocity = Vec3::zero();
                self.fly_velocity = Vec3::zero();
                if self.fly_mode {
                    self.vertical_velocity = 0.0;
                }
                crate::log_info!(
                    "PLAYER",
                    "Flight mode toggled by double-tap jump: {}",
                    self.fly_mode
                );
            } else {
                self.jump_double_tap_timer = 0.35;
            }
        }

        if !self.chat.is_open && self.controls.is_just_pressed(Action::ToggleFly) {
            if self.can_fly() {
                self.fly_mode = !self.fly_mode;
                self.horiz_velocity = Vec3::zero();
                self.fly_velocity = Vec3::zero();
                crate::log_debug!("PLAYER", "Flight mode: {}", self.fly_mode);
            } else {
                self.chat.add_info("Flight is disabled in Survival mode.");
            }
        }

        if !self.chat.is_open && self.controls.is_just_pressed(Action::ToggleGamemode) {
            if self.permission_level >= 2 {
                let target_cmd = if self.player.gamemode == GameMode::Survival {
                    "/gamemode creative"
                } else {
                    "/gamemode survival"
                };
                self.send_session_chat(target_cmd);
            } else {
                self.chat
                    .add_error("You do not have permission to change game mode.");
            }
        }

        if self.player.gamemode.is_spectator() {
            self.fly_mode = true;
        } else if self.fly_mode && !self.can_fly() {
            self.fly_mode = false;
            self.fly_velocity = Vec3::zero();
        }

        if !self.chat.is_open && self.controls.is_just_pressed(Action::SwapOffhand) {
            let sel = self.player.selected_hotbar_slot as usize;
            std::mem::swap(
                &mut self.player.inventory.hotbar[sel],
                &mut self.player.inventory.offhand,
            );
            self.send_session_inventory_layout();
        }

        // Camera Perspective cycling (First Person -> Third Person Back -> Third Person Front)
        if !self.chat.is_open && self.controls.is_just_pressed(Action::CameraPerspective) {
            self.camera_perspective = match self.camera_perspective {
                CameraPerspective::FirstPerson => CameraPerspective::ThirdPersonBack,
                CameraPerspective::ThirdPersonBack => CameraPerspective::ThirdPersonFront,
                CameraPerspective::ThirdPersonFront => CameraPerspective::FirstPerson,
            };
            let mode_str = match self.camera_perspective {
                CameraPerspective::FirstPerson => "Perspective: First Person",
                CameraPerspective::ThirdPersonBack => "Perspective: Third Person (Back)",
                CameraPerspective::ThirdPersonFront => "Perspective: Third Person (Front)",
            };
            self.chat
                .add_message(mode_str.to_string(), crate::ui::pack_color(0.4, 0.9, 1.0));
            crate::log_info!("CAMERA", "{}", mode_str);
        }

        let sneak_btn_down = !self.chat.is_open && self.controls.is_active(Action::Sneak);
        let sneak_just_pressed =
            !self.chat.is_open && self.controls.is_just_pressed(Action::Sneak);
        self.prev_sneak_btn = sneak_btn_down;

        if self.settings.sneak_mode == crate::core::settings::SneakMode::Toggle {
            if sneak_just_pressed {
                self.crouch_toggled = !self.crouch_toggled;
            }
        } else {
            self.crouch_toggled = sneak_btn_down;
        }

        let is_crouching = !self.fly_mode && self.crouch_toggled;

        let target_eye = if is_crouching {
            CROUCH_EYE_OFFSET
        } else {
            STANDING_EYE_OFFSET
        };
        let target_h = if is_crouching {
            CROUCH_HEIGHT
        } else {
            STANDING_HEIGHT
        };
        let t_eye = 1.0 - (-14.0 * dt).exp();
        let old_eye = self.current_eye_offset;
        self.current_eye_offset += (target_eye - self.current_eye_offset) * t_eye;
        self.current_player_height += (target_h - self.current_player_height) * t_eye;

        if !self.fly_mode {
            self.camera.position.y += self.current_eye_offset - old_eye;
        }

        if self.sprint_double_tap_timer > 0.0 {
            self.sprint_double_tap_timer = (self.sprint_double_tap_timer - dt).max(0.0);
        }

        let can_sprint =
            self.player.gamemode == GameMode::Creative || self.player.hunger > 6.0;

        if !self.chat.is_open && self.controls.is_just_pressed(Action::MoveForward) {
            if self.sprint_double_tap_timer > 0.0 && can_sprint && !is_crouching {
                self.sprint_double_tap_active = true;
                self.sprint_double_tap_timer = 0.0;
            } else {
                self.sprint_double_tap_timer = 0.32;
            }
        }
        if self.chat.is_open
            || !self.controls.is_active(Action::MoveForward)
            || !can_sprint
            || is_crouching
        {
            self.sprint_double_tap_active = false;
        }

        let sprint_btn_down = !self.chat.is_open
            && (self.controls.is_active(Action::Sprint) || input.gp_left_stick_y > 0.85);
        let sprint_just_pressed = !self.chat.is_open
            && (self.controls.is_just_pressed(Action::Sprint)
                || (input.gp_left_stick_y > 0.85 && !self.prev_sprint_btn));
        self.prev_sprint_btn = sprint_btn_down;

        if self.settings.sprint_mode == crate::core::settings::SprintMode::Toggle {
            if sprint_just_pressed && can_sprint && !is_crouching {
                self.sprint_toggled = !self.sprint_toggled;
            }
            if self.sprint_double_tap_active && can_sprint && !is_crouching {
                self.sprint_toggled = true;
            }
            if !can_sprint || is_crouching || wish_dir.length_sq() <= 0.01 {
                self.sprint_toggled = false;
            }
        } else {
            self.sprint_toggled = sprint_btn_down || self.sprint_double_tap_active;
        }

        let is_sprinting =
            !is_crouching && can_sprint && self.sprint_toggled && wish_dir.length_sq() > 0.01;

        let base_fov_deg = if is_sprinting {
            self.settings.fov_deg + 15.0
        } else if is_crouching {
            self.settings.fov_deg - 5.0
        } else {
            self.settings.fov_deg
        };
        let target_fov_deg = if self.zoom_active {
            (base_fov_deg / self.zoom_factor).max(8.0)
        } else {
            base_fov_deg
        };
        let target_fov = target_fov_deg.to_radians();
        let fov_rate = if self.zoom_active { 14.0 } else { 10.0 };
        let t_fov = 1.0 - (-fov_rate * dt).exp();
        self.camera.fov_y += (target_fov - self.camera.fov_y) * t_fov;

        (wish_dir, is_crouching, is_sprinting)
    }

    pub(crate) fn tick_paused_multiplayer_physics(&mut self, dt: f32, out: &mut AppOutput) {
        if self.damage_tilt_timer > 0.0 {
            self.damage_tilt_timer = (self.damage_tilt_timer - dt).max(0.0);
        }
        let t_eye = 1.0 - (-14.0 * dt).exp();
        let old_eye = self.current_eye_offset;
        self.current_eye_offset += (STANDING_EYE_OFFSET - self.current_eye_offset) * t_eye;
        self.current_player_height += (STANDING_HEIGHT - self.current_player_height) * t_eye;
        if !self.fly_mode {
            self.camera.position.y += self.current_eye_offset - old_eye;
        }
        self.update_player_locomotion_inner(dt, Vec3::zero(), false, false, true, out);
    }

    pub(super) fn update_player_locomotion(
        &mut self,
        dt: f32,
        _input: &InputState,
        wish_dir: Vec3,
        is_crouching: bool,
        is_sprinting: bool,
        out: &mut AppOutput,
    ) {
        self.update_player_locomotion_inner(dt, wish_dir, is_crouching, is_sprinting, false, out);
    }

    fn update_player_locomotion_inner(
        &mut self,
        dt: f32,
        wish_dir: Vec3,
        is_crouching: bool,
        is_sprinting: bool,
        neutralize_input: bool,
        out: &mut AppOutput,
    ) {
        let allow_input = !neutralize_input && !self.chat.is_open;
        self.prev_camera_pos = self.camera.position;

        let move_speed = if is_crouching {
            SNEAK_SPEED
        } else if is_sprinting {
            SPRINT_SPEED
        } else {
            WALK_SPEED
        };

        if self.fly_mode {
            let mut move_dir = wish_dir;
            if allow_input && self.controls.is_active(Action::Jump) {
                move_dir.y += 1.0;
            }
            if allow_input && self.controls.is_active(Action::Sneak) {
                move_dir.y -= 1.0;
            }
            if move_dir.length_sq() > 1.0 {
                move_dir = move_dir.normalized();
            }

            let fly_fast = allow_input
                && (self.controls.is_active(Action::Sprint) || self.sprint_double_tap_active);
            let fly_mult = if fly_fast { 2.0 } else { 1.0 };
            let target_fly = move_dir * (FLY_SPEED * fly_mult);
            let t_fly = 1.0 - (-14.0 * dt).exp();
            self.fly_velocity = self.fly_velocity.lerp(target_fly, t_fly);

            let motion = self.fly_velocity * dt;
            if self.player.gamemode.is_spectator() {
                self.camera.position += motion;
            } else {
                move_flying_player_with_collision(
                    &self.world,
                    &mut self.camera.position,
                    motion,
                    &mut self.fly_velocity,
                    self.current_eye_offset,
                    self.current_player_height,
                );
            }
            self.vertical_velocity = 0.0;
            self.horiz_velocity = Vec3::zero();
            self.camera_step_y_offset = 0.0;
            self.player.head_underwater = matches!(
                self.world.get_block(self.camera.position.floor_to_ivec()),
                BlockId::Water | BlockId::Kelp | BlockId::Seagrass
            );
            self.player.air = self.player.max_air;
            self.clamp_camera_to_world_border();
            self.check_seamless_portal_crossing();
            self.update_ambient_and_biome(dt, fly_fast, self.player.head_underwater);
            return;
        }

        if self.world.is_remote_world
            && !self
                .world
                .is_chunk_loaded_at(self.camera.position.x.floor() as i32, self.camera.position.z.floor() as i32)
        {
            self.vertical_velocity = 0.0;
            self.horiz_velocity = Vec3::zero();
            self.camera_step_y_offset = 0.0;
            self.player.fall_distance = 0.0;
            return;
        }

        let feet_pos = Vec3::new(
            self.camera.position.x,
            self.camera.position.y - self.current_eye_offset - 0.08,
            self.camera.position.z,
        );
        let feet_block = self.world.get_block(feet_pos.floor_to_ivec());
        let eye_block = self.world.get_block(self.camera.position.floor_to_ivec());
        self.player.head_underwater =
            matches!(eye_block, BlockId::Water | BlockId::Kelp | BlockId::Seagrass);
        let in_water = matches!(feet_block, BlockId::Water | BlockId::Kelp | BlockId::Seagrass)
            || matches!(eye_block, BlockId::Water | BlockId::Kelp | BlockId::Seagrass);
        let in_lava = feet_block == BlockId::Lava || eye_block == BlockId::Lava;
        let on_soul_sand = feet_block == BlockId::SoulSand;

        // Dolphin's Grace: swimming near a dolphin grants * 1.85 swim speed boost
        let near_dolphin = in_water
            && self.mob_manager.mobs.iter().any(|m| {
                m.kind == crate::gameplay::mob::MobKind::Dolphin
                    && m.health > 0.0
                    && (m.pos - self.camera.position).length_sq() < 196.0
            });
        let swim_speed = if near_dolphin {
            SWIM_SPEED * 1.85
        } else {
            SWIM_SPEED
        };

        let effective_walk = if on_soul_sand {
            move_speed * 0.55
        } else {
            move_speed
        };
        let target_horiz = wish_dir
            * (if in_lava {
                SWIM_SPEED * 0.55
            } else if in_water {
                swim_speed
            } else {
                effective_walk
            });
        let on_ice = feet_block == BlockId::Ice;
        let in_ladder = player_touches_ladder(
            &self.world,
            Vec3::new(
                self.camera.position.x,
                self.camera.position.y - self.current_eye_offset,
                self.camera.position.z,
            ),
            PLAYER_HALF_WIDTH,
            self.current_player_height,
        );
        let damping = if in_lava {
            12.0
        } else if in_water {
            8.0
        } else if self.on_ground {
            if on_ice {
                2.0
            } else if is_crouching {
                18.0
            } else {
                15.0
            }
        } else {
            2.0
        };
        let t_horiz = 1.0 - (-damping * dt).exp();
        self.horiz_velocity = self.horiz_velocity.lerp(target_horiz, t_horiz);

        if in_ladder {
            self.player.fall_distance = 0.0;
            if allow_input && self.controls.is_active(Action::Jump) {
                self.vertical_velocity = 3.5;
            } else if is_crouching {
                self.vertical_velocity = 0.0;
            } else if wish_dir.length_sq() > 0.01 {
                self.vertical_velocity = 2.4;
            } else {
                self.vertical_velocity = -1.2;
            }
        } else if in_lava {
            self.vertical_velocity = (self.vertical_velocity - 2.5 * dt).max(-1.8);
            if allow_input && self.controls.is_active(Action::Jump) {
                self.vertical_velocity = 2.2;
            }
        } else if in_water {
            self.vertical_velocity = (self.vertical_velocity - 4.0 * dt).max(-2.5);
            if allow_input && self.controls.is_active(Action::Jump) {
                self.vertical_velocity = 3.2;
            }
        } else {
            self.vertical_velocity =
                (self.vertical_velocity - GRAVITY * dt).max(-TERMINAL_VELOCITY);

            let mut should_jump =
                allow_input && self.controls.is_active(Action::Jump) && self.on_ground;

            // Auto-jump logic
            if !should_jump
                && self.settings.jump_mode == crate::core::settings::JumpMode::AutoJump
                && self.on_ground
                && wish_dir.length_sq() > 0.01
            {
                let check_dir = wish_dir.normalized();
                let feet_y = self.camera.position.y - self.current_eye_offset;
                let probe_origin = Vec3::new(self.camera.position.x, feet_y, self.camera.position.z);
                let step_ahead = check_dir * 0.65;

                let probe_feet = (probe_origin + step_ahead + Vec3::new(0.0, 0.2, 0.0)).floor_to_ivec();
                let probe_head = (probe_origin + step_ahead + Vec3::new(0.0, 1.2, 0.0)).floor_to_ivec();
                let probe_above = (probe_origin + Vec3::new(0.0, 2.0, 0.0)).floor_to_ivec();

                if self.world.get_block(probe_feet).is_solid()
                    && !self.world.get_block(probe_head).is_solid()
                    && !self.world.get_block(probe_above).is_solid()
                {
                    should_jump = true;
                }
            }

            if should_jump {
                self.vertical_velocity = self.player.effective_jump_speed(JUMP_SPEED);
                self.audio
                    .play_sound(crate::audio::SoundId::PlayerJump, 0.75, 1.0);
                if is_sprinting && wish_dir.length_sq() > 0.01 {
                    self.horiz_velocity =
                        self.horiz_velocity + wish_dir.normalized() * SPRINT_JUMP_BOOST;
                    self.player.exhaustion += 0.2;
                } else {
                    self.player.exhaustion += 0.05;
                }
            }
        }

        let old_y = self.camera.position.y;
        let motion = Vec3::new(
            self.horiz_velocity.x,
            self.vertical_velocity,
            self.horiz_velocity.z,
        ) * dt;
        let prev_grounded = self.was_on_ground;
        self.on_ground = move_player_with_collision(
            &self.world,
            &mut self.camera.position,
            motion,
            &mut self.vertical_velocity,
            self.current_eye_offset,
            self.current_player_height,
            is_crouching,
        );
        self.was_on_ground = self.on_ground;
        let dy = self.camera.position.y - old_y;
        update_stair_camera_step_offset(
            &mut self.camera_step_y_offset,
            dy,
            prev_grounded,
            self.on_ground,
            self.player.fall_distance,
            self.vertical_velocity,
            self.fly_mode,
            in_water || in_lava,
            dt,
        );
        if !prev_grounded && self.on_ground && self.player.fall_distance > 0.4 {
            self.audio
                .play_sound(crate::audio::SoundId::PlayerLand, 0.85, 1.0);
        }
        if self.on_ground {
            self.player.fall_distance = 0.0;
        } else if self.vertical_velocity < 0.0 && !self.fly_mode && !in_water && !in_lava {
            self.player.fall_distance += old_y - self.camera.position.y;
        } else if self.vertical_velocity > 0.0 || self.fly_mode || in_water || in_lava {
            self.player.fall_distance = 0.0;
        }

        self.clamp_camera_to_world_border();
        self.check_seamless_portal_crossing();
        self.update_ambient_and_biome(dt, is_sprinting, in_water);
        let _ = out;
    }

    fn clamp_camera_to_world_border(&mut self) {
        if !self.server_world_border.is_enabled() {
            return;
        }
        let (cx, cz) = self.server_world_border.clamp_xz(
            self.camera.position.x,
            self.camera.position.z,
            PLAYER_HALF_WIDTH + 0.05,
        );
        if (cx - self.camera.position.x).abs() > 1e-5 {
            self.camera.position.x = cx;
            self.horiz_velocity.x = 0.0;
            self.fly_velocity.x = 0.0;
        }
        if (cz - self.camera.position.z).abs() > 1e-5 {
            self.camera.position.z = cz;
            self.horiz_velocity.z = 0.0;
            self.fly_velocity.z = 0.0;
        }
    }

    fn check_seamless_portal_crossing(&mut self) {
        if self.world.portals.is_empty()
            || (!self.server_enable_rether
                && self.world.active_dimension == crate::world::DimensionId::Overworld)
        {
            return;
        }
        let p0 = self.prev_camera_pos;
        let p1 = self.camera.position;
        if (p1 - p0).length_sq() < 1e-10 {
            return;
        }
        let active_dim = self.world.active_dimension;
        let mut crossed_link = None;
        for link in &self.world.portals {
            let src = link.frame_for(active_dim);
            let d0 = src.plane_signed_dist(p0);
            let d1 = src.plane_signed_dist(p1);
            let crossed = (d0 <= 0.0 && d1 > 0.0) || (d0 >= 0.0 && d1 < 0.0);
            if !crossed {
                continue;
            }
            let denom = (d0 - d1).abs();
            if denom < 1e-6 {
                continue;
            }
            let t = (d0.abs() / denom).clamp(0.0, 1.0);
            let hit_p = p0.lerp(p1, t);
            if src.contains_point_in_opening(hit_p, 0.15) {
                crossed_link = Some(*link);
                break;
            }
        }
        if let Some(link) = crossed_link {
            let delta = link.translation_from(active_dim);
            self.horiz_velocity = link.transform_velocity(active_dim, self.horiz_velocity);
            self.fly_velocity = link.transform_velocity(active_dim, self.fly_velocity);
            self.camera.yaw += link.yaw_delta_from(active_dim);
            self.world.swap_active_dimension();
            self.camera.position = self.camera.position + delta;
            self.prev_camera_pos = self.camera.position;
            self.world.player_position = self.camera.position;
            self.player.fall_distance = 0.0;
            self.pending_portal_confirm = Some((
                self.world.active_dimension,
                self.camera.position,
                self.total_time,
            ));
            self.renderer.swap_dimension_caches();
            std::mem::swap(&mut self.mob_manager, &mut self.portal_mob_manager);
            let new_dim = self.world.active_dimension.to_u8();
            if let Some(client) = &mut self.net_client {
                client.send_position(
                    self.camera.position,
                    self.camera.yaw,
                    self.camera.pitch,
                    self.crouch_toggled,
                    self.sprint_toggled,
                    self.player.is_blocking,
                    new_dim,
                );
                client.last_move_sent = crate::platform::system::monotonic_seconds();
            } else if let Some(session) = &mut self.local_session {
                session.send_position(
                    self.camera.position,
                    self.camera.yaw,
                    self.camera.pitch,
                    self.crouch_toggled,
                    self.sprint_toggled,
                    self.player.is_blocking,
                    new_dim,
                );
            }
            self.audio
                .play_sound(crate::audio::SoundId::PortalTravel, 0.95, 1.0);
            if !self.settings.mute_audio && self.settings.music_volume > 0.001 {
                let soundtrack_category = match self.player.gamemode {
                    GameMode::Creative | GameMode::Spectator => {
                        crate::audio::SoundtrackCategory::Creative
                    }
                    GameMode::Survival | GameMode::Adventure => {
                        crate::audio::SoundtrackCategory::Survival
                    }
                };
                self.soundtrack.transition_to_dimension(
                    self.world.active_dimension,
                    soundtrack_category,
                    true,
                    &mut self.audio,
                );
            }
            crate::log_info!(
                "PORTAL",
                "Seamless transition into {:?}",
                self.world.active_dimension
            );
        }
    }

    pub(super) fn update_post_movement_bounds_and_hotbar(&mut self, dt: f32, input: &InputState) {
        self.player.tick_effects(dt);
        if self.player.invulnerability_timer > 0.0 {
            self.player.invulnerability_timer -= dt;
        }
        if self.damage_tilt_timer > 0.0 {
            self.damage_tilt_timer = (self.damage_tilt_timer - dt).max(0.0);
        }
        if self.camera.position.y > 250.0 {
            self.camera.position.y = 250.0;
            self.vertical_velocity = self.vertical_velocity.min(0.0);
        }

        if !self.chat.is_open {
            let hotbar_scroll = if self.zoom_active {
                0.0
            } else {
                input.scroll_delta
            };
            let step = crate::app::containers::inventory::resolve_hotbar_scroll_step(
                hotbar_scroll,
                self.settings.invert_scroll,
                self.controls.is_just_pressed(Action::HotbarPrev),
                self.controls.is_just_pressed(Action::HotbarNext),
            );
            if step < 0 {
                self.player.selected_hotbar_slot = if self.player.selected_hotbar_slot == 0 {
                    9
                } else {
                    self.player.selected_hotbar_slot - 1
                };
            } else if step > 0 {
                self.player.selected_hotbar_slot = if self.player.selected_hotbar_slot >= 9 {
                    0
                } else {
                    self.player.selected_hotbar_slot + 1
                };
            }

            for i in 0..10 {
                if input.key_digits[i] {
                    self.player.selected_hotbar_slot = i as u8;
                }
            }
        }

        self.player.update_held_item_tracker(dt);
    }
}

/// Applies light camera-only vertical smoothing for small grounded stair/slab steps (`<= 0.65`),
/// clearing immediately on jumps, real falls, flight, or fluid immersion.
pub(crate) fn update_stair_camera_step_offset(
    offset: &mut f32,
    dy: f32,
    prev_grounded: bool,
    on_ground: bool,
    fall_distance: f32,
    vertical_velocity: f32,
    fly_mode: bool,
    in_fluid: bool,
    dt: f32,
) {
    if fly_mode || in_fluid {
        *offset = 0.0;
        return;
    }
    if prev_grounded && on_ground && dy.abs() > 0.05 && dy.abs() <= 0.65 {
        *offset = (*offset - dy).clamp(-0.65, 0.65);
    } else if !prev_grounded && on_ground && dy < -0.05 && dy >= -0.65 && fall_distance <= 0.65 {
        *offset = (*offset - dy).clamp(-0.65, 0.65);
    } else if (!on_ground && (vertical_velocity > 0.05 || fall_distance > 0.65))
        || (!prev_grounded && on_ground && fall_distance > 0.65)
    {
        *offset = 0.0;
        return;
    }
    *offset *= (-dt.clamp(0.0, 0.25) * 26.0).exp();
    if offset.abs() < 0.001 {
        *offset = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        step_zoom_state, update_stair_camera_step_offset, zoom_sensitivity_scale,
        DEFAULT_ZOOM_FACTOR, MAX_ZOOM_FACTOR, MIN_ZOOM_FACTOR,
    };

    #[test]
    fn zoom_state_resets_adjusts_on_scroll_and_scales_mouse_sensitivity() {
        let mut active = false;
        let mut factor = 6.0;

        step_zoom_state(&mut active, &mut factor, true, 0.0, false);
        assert!(active);
        assert_eq!(factor, DEFAULT_ZOOM_FACTOR);

        for _ in 0..20 {
            step_zoom_state(&mut active, &mut factor, true, 1.0, false);
        }
        assert!((factor - MAX_ZOOM_FACTOR).abs() < 1e-4);

        for _ in 0..30 {
            step_zoom_state(&mut active, &mut factor, true, -1.0, false);
        }
        assert!((factor - MIN_ZOOM_FACTOR).abs() < 1e-4);

        let zoomed_rad = (70.0f32 / DEFAULT_ZOOM_FACTOR).to_radians();
        let sens = zoom_sensitivity_scale(zoomed_rad, 70.0);
        assert!((sens - 1.0 / DEFAULT_ZOOM_FACTOR).abs() < 1e-3);
        assert!((zoom_sensitivity_scale(70.0f32.to_radians(), 70.0) - 1.0).abs() < 1e-5);

        step_zoom_state(&mut active, &mut factor, false, 1.0, false);
        assert!(!active);
    }

    #[test]
    fn stair_step_up_and_down_smooth_lightly_over_few_frames() {
        let mut offset = 0.0f32;
        let dt = 1.0 / 60.0;

        update_stair_camera_step_offset(&mut offset, 0.5, true, true, 0.0, 0.0, false, false, dt);
        assert!(offset < -0.25 && offset > -0.5, "step-up should pull camera up softly, got {offset}");
        for _ in 0..8 {
            update_stair_camera_step_offset(&mut offset, 0.0, true, true, 0.0, 0.0, false, false, dt);
        }
        assert!(offset.abs() < 0.05, "step-up smoothing must settle within ~8 frames, got {offset}");

        offset = 0.0;
        update_stair_camera_step_offset(&mut offset, -0.5, false, true, 0.5, -2.0, false, false, dt);
        assert!(offset > 0.25 && offset < 0.5, "step-down should cushion drop softly, got {offset}");
        for _ in 0..8 {
            update_stair_camera_step_offset(&mut offset, 0.0, true, true, 0.0, 0.0, false, false, dt);
        }
        assert!(offset.abs() < 0.05, "step-down smoothing must settle within ~8 frames, got {offset}");
    }

    #[test]
    fn real_jumps_falls_flight_and_fluid_clear_step_smoothing() {
        let dt = 1.0 / 60.0;
        let mut offset = -0.35;
        update_stair_camera_step_offset(&mut offset, 0.2, true, false, 0.0, 8.0, false, false, dt);
        assert_eq!(offset, 0.0, "jump must clear smoothing immediately");

        offset = 0.3;
        update_stair_camera_step_offset(&mut offset, -0.8, false, true, 1.4, -5.0, false, false, dt);
        assert_eq!(offset, 0.0, "real fall landing must not smooth");

        offset = -0.3;
        update_stair_camera_step_offset(&mut offset, 0.5, true, true, 0.0, 0.0, true, false, dt);
        assert_eq!(offset, 0.0, "flight mode must reset smoothing");

        offset = -0.3;
        update_stair_camera_step_offset(&mut offset, 0.5, true, true, 0.0, 0.0, false, true, dt);
        assert_eq!(offset, 0.0, "fluid immersion must reset smoothing");
    }
}
