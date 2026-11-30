//! UI pinch-to-zoom, swipe scrolling, button role pulses, and state cleanup for `TouchTracker`.
//! Evaluates multi-finger UI gestures and synchronizes continuous button/joystick states.

#![allow(dead_code)]

use super::touch::TouchTracker;
use super::touch_types::{MenuTouchMode, TouchRole, TouchUiKind, HOLD_MINE_DELAY_SECS};

impl TouchTracker {
    pub(super) fn handle_ui_move(
        &mut self,
        pointer_id: i32,
        norm_x: f32,
        norm_y: f32,
        ui_kind: TouchUiKind,
    ) {
        let ui_pointer_count = self
            .roles
            .values()
            .filter(|r| matches!(r, TouchRole::UiPointer { .. }))
            .count();

        if ui_pointer_count >= 2 {
            if ui_kind == TouchUiKind::WorldMap {
                if let Some(new_dist) = self.current_ui_pinch_distance() {
                    if let Some(prev_dist) = self.prev_pinch_dist {
                        let diff = new_dist - prev_dist;
                        if diff.abs() >= 10.0 {
                            self.scroll_delta += diff / 22.0;
                            self.prev_pinch_dist = Some(new_dist);
                        }
                    } else {
                        self.prev_pinch_dist = Some(new_dist);
                    }
                }
            } else if let Some(TouchRole::UiPointer { last_y, dragged, .. }) =
                self.roles.get_mut(&pointer_id)
            {
                let dy = norm_y - *last_y;
                *last_y = norm_y;
                *dragged = true;
                self.scroll_delta += dy / 28.0;
            }
            return;
        }

        self.ui_touch_pos = Some((norm_x, norm_y));
        if let Some(TouchRole::UiPointer {
            start_x,
            start_y,
            last_x,
            last_y,
            dragged,
            scroll_enabled,
            scroll_accum_y,
            ..
        }) = self.roles.get_mut(&pointer_id)
        {
            if (norm_x - *start_x).hypot(norm_y - *start_y) > 10.0 {
                *dragged = true;
            }
            let dy = norm_y - *last_y;
            *last_x = norm_x;
            *last_y = norm_y;

            if *scroll_enabled && *dragged {
                *scroll_accum_y += dy;
                while *scroll_accum_y >= 22.0 {
                    *scroll_accum_y -= 22.0;
                    self.scroll_delta += 1.0;
                }
                while *scroll_accum_y <= -22.0 {
                    *scroll_accum_y += 22.0;
                    self.scroll_delta -= 1.0;
                }
            }
        }
    }

    pub(super) fn current_ui_pinch_distance(&self) -> Option<f32> {
        let mut pts = self.roles.iter().filter_map(|(&pid, role)| {
            if matches!(role, TouchRole::UiPointer { .. }) {
                self.touches.get(&pid).copied()
            } else {
                None
            }
        });
        let (x0, y0) = pts.next()?;
        let (x1, y1) = pts.next()?;
        Some((x1 - x0).hypot(y1 - y0))
    }

    pub(super) fn apply_role_press(&mut self, role: TouchRole, fly_mode: bool) {
        match role {
            TouchRole::JumpButton(_) => {
                self.btn_jump = true;
                self.btn_jump_pulse = true;
            }
            TouchRole::SneakButton => {
                self.btn_sneak_held = true;
                if !fly_mode {
                    self.sneak_latched = !self.sneak_latched;
                }
            }
            TouchRole::SprintButton => self.btn_sprint = !self.btn_sprint,
            TouchRole::MineButton(_) => {
                self.btn_mine = true;
                self.btn_mine_pulse = true;
            }
            TouchRole::PlaceButton(_) => {
                self.btn_place_held = true;
                self.btn_place_pulse = true;
            }
            TouchRole::DropButton => self.btn_drop_just = true,
            TouchRole::OffhandSlot => self.offhand_swap_just = true,
            TouchRole::MenuButton => self.btn_menu_just = true,
            TouchRole::InventoryButton => self.btn_inv_just = true,
            TouchRole::ChatButton => self.btn_chat_just = true,
            TouchRole::QuestButton => self.btn_quest_just = true,
            TouchRole::MapButton => self.btn_map_just = true,
            TouchRole::MinimapModeButton => self.btn_minimap_mode_just = true,
            TouchRole::FlyButton => self.btn_fly_just = true,
            TouchRole::CamButton => self.btn_cam_just = true,
            TouchRole::HotbarSlot(slot) => self.selected_hotbar = Some(slot),
            TouchRole::CloseMenuButton => self.btn_menu_just = true,
            TouchRole::ContainerModeToggle(mode) => {
                self.menu_mode = if self.menu_mode == mode {
                    MenuTouchMode::Normal
                } else {
                    mode
                };
            }
            TouchRole::ChatSendButton => self.key_enter_just = true,
            TouchRole::ChatSlashButton => self.btn_slash_just = true,
            TouchRole::ChatTabButton => self.btn_tab_just = true,
            TouchRole::ChatPrevButton => self.btn_up_just = true,
            TouchRole::ChatNextButton => self.btn_down_just = true,
            TouchRole::MapZoomInButton => self.scroll_delta += 1.5,
            TouchRole::MapZoomOutButton => self.scroll_delta -= 1.5,
            _ => {}
        }
    }

    pub(super) fn refresh_held_buttons(&mut self) {
        self.btn_jump = self.key_jump
            || self
                .roles
                .values()
                .any(|role| matches!(role, TouchRole::JumpButton(_)));
        self.btn_sneak_held = self.key_sneak
            || self
                .roles
                .values()
                .any(|role| matches!(role, TouchRole::SneakButton));
        self.btn_place_held = self.key_place_held
            || self
                .roles
                .values()
                .any(|role| matches!(role, TouchRole::PlaceButton(_)));
        self.btn_mine = self.key_mine
            || self
                .roles
                .values()
                .any(|role| matches!(role, TouchRole::MineButton(_)))
            || self.roles.values().any(|role| match role {
                TouchRole::CameraLook {
                    start_time,
                    is_dragging,
                    is_mining_hold,
                    ..
                } => {
                    *is_mining_hold
                        || (!*is_dragging && start_time.elapsed().as_secs_f32() >= HOLD_MINE_DELAY_SECS)
                }
                _ => false,
            });
    }

    pub(super) fn refresh_joystick(&mut self) {
        let joystick = self.roles.iter().find_map(|(&pointer_id, role)| {
            if let TouchRole::MovementJoystick { origin_x, origin_y } = role {
                self.touches
                    .get(&pointer_id)
                    .map(|&(x, y)| (*origin_x, *origin_y, x - *origin_x, y - *origin_y))
            } else {
                None
            }
        });
        if let Some((ox, oy, dx, dy)) = joystick {
            self.joystick_origin = Some((ox, oy));
            self.update_joystick(dx, dy);
        } else {
            self.joystick_origin = None;
            self.stick_x = 0.0;
            self.stick_y = 0.0;
            self.stick_sprinting = false;
        }
    }

    pub(super) fn cancel_touches(&mut self) {
        self.touches.clear();
        self.roles.clear();
        self.prev_pinch_dist = None;
        self.ui_pointer_down = false;
        self.ui_click_latch_frames = 0;
        self.ui_right_click_pulse = false;
        self.pending_container_drop = None;
        self.mouse_dx = 0.0;
        self.mouse_dy = 0.0;
        self.scroll_delta = 0.0;
        self.tap_world_pulse = false;
        self.btn_jump_pulse = false;
        self.btn_mine_pulse = false;
        self.btn_place_pulse = false;
        self.joystick_origin = None;
        self.stick_x = 0.0;
        self.stick_y = 0.0;
        self.stick_sprinting = false;
        self.refresh_held_buttons();
    }

    /// Returns `(x, y, progress_0_to_1, is_mining_active)` for the hold-to-mine visual ring.
    pub fn active_hold_ring(&self) -> Option<(f32, f32, f32, bool)> {
        self.roles.iter().find_map(|(&pid, role)| match role {
            TouchRole::CameraLook {
                start_time,
                is_dragging: false,
                is_mining_hold,
                ..
            } => {
                let elapsed = start_time.elapsed().as_secs_f32();
                if *is_mining_hold || elapsed >= 0.05 {
                    let &(x, y) = self.touches.get(&pid)?;
                    let progress = (elapsed / HOLD_MINE_DELAY_SECS).clamp(0.0, 1.0);
                    Some((x, y, progress, *is_mining_hold))
                } else {
                    None
                }
            }
            _ => None,
        })
    }
}
