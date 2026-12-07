//! Engine-neutral gamepad virtual cursor, D-Pad slot snapping, and analog UI scrolling.
//! Synthesizes pointer coordinates and scroll steps for containers, WorldMap, Multiplayer, and ControlsRebind.

use crate::features::player::GameMode;
use crate::features::ui::controls_ui::{ControlsRebindLayout, VISIBLE_REBIND_ROWS};
use crate::features::ui::draw::draw_cursor_pointer;
use crate::features::ui::inventory::{filter_creative_blocks, InventoryLayout, CREATIVE_TABS};
use crate::features::ui::widgets::{Grid, Rect};
use crate::features::ui::{ChestLayout, FurnaceLayout};

use super::{GameState, InputState, RustCraftApp};

impl RustCraftApp {
    /// Synchronizes and advances the virtual gamepad cursor, D-Pad slot snapping, and Right-Stick scrolling.
    pub(super) fn prepare_gamepad_ui_input(
        &mut self,
        dt: f32,
        input: &mut InputState,
        mouse_moved: bool,
    ) {
        let max_x = (self.width.saturating_sub(5)).max(4) as f32;
        let max_y = (self.height.saturating_sub(5)).max(4) as f32;
        self.gp_cursor_pos.0 = self.gp_cursor_pos.0.clamp(4.0, max_x);
        self.gp_cursor_pos.1 = self.gp_cursor_pos.1.clamp(4.0, max_y);

        if mouse_moved {
            if let Some((mx, my)) = input.mouse_pos {
                self.gp_cursor_pos = (mx.clamp(4.0, max_x), my.clamp(4.0, max_y));
            }
        }

        if !self.is_gamepad_active {
            self.gp_scroll_accum = 0.0;
            return;
        }

        // Smooth Right-Stick vertical scrolling for scrollable menus and catalogs
        let uses_rstick_scroll = match self.state {
            GameState::SaveSelect
            | GameState::Questbook
            | GameState::AchievementTree
            | GameState::ControlsRebind(_)
            | GameState::VillagerTrade { .. } => true,
            GameState::Inventory => {
                (self.player.gamemode == GameMode::Creative
                    && self.player.creative_tab < CREATIVE_TABS.len() - 1)
                    || (self.player.gamemode != GameMode::Creative && self.recipe_book_open)
            }
            GameState::WorldMap => self.worldmap.showing_waypoint_manager,
            _ => false,
        };

        if uses_rstick_scroll && input.gp_right_stick_y.abs() > 0.2 {
            self.gp_scroll_accum += input.gp_right_stick_y * 9.5 * dt;
            while self.gp_scroll_accum >= 1.0 {
                self.gp_scroll_accum -= 1.0;
                input.scroll_delta += 1.0;
            }
            while self.gp_scroll_accum <= -1.0 {
                self.gp_scroll_accum += 1.0;
                input.scroll_delta -= 1.0;
            }
        } else {
            self.gp_scroll_accum = 0.0;
        }

        if !self.state_uses_gamepad_cursor() {
            return;
        }

        // Analog stick free-cursor movement
        let (stick_x, stick_y) = match self.state {
            GameState::WorldMap
                if !self.worldmap.creating_waypoint
                    && !self.worldmap.showing_waypoint_manager
                    && self.worldmap.context_menu.is_none() =>
            {
                // Left stick pans map in WorldMap; Right stick aims map cursor
                (input.gp_right_stick_x, input.gp_right_stick_y)
            }
            _ if uses_rstick_scroll => (input.gp_left_stick_x, input.gp_left_stick_y),
            _ => (
                (input.gp_left_stick_x + input.gp_right_stick_x).clamp(-1.0, 1.0),
                (input.gp_left_stick_y + input.gp_right_stick_y).clamp(-1.0, 1.0),
            ),
        };

        if stick_x.abs() > 0.01 || stick_y.abs() > 0.01 {
            let speed = 540.0 * self.settings.gamepad_sensitivity.clamp(0.4, 2.5);
            let curve_x = stick_x * (0.45 + 0.55 * stick_x.abs());
            let curve_y = stick_y * (0.45 + 0.55 * stick_y.abs());
            self.gp_cursor_pos.0 = (self.gp_cursor_pos.0 + curve_x * speed * dt).clamp(4.0, max_x);
            self.gp_cursor_pos.1 = (self.gp_cursor_pos.1 - curve_y * speed * dt).clamp(4.0, max_y);
        }

        // D-Pad directional slot/button snapping
        let dpad_dir = if input.gp_dpad_up_just_pressed {
            Some((0.0_f32, -1.0_f32))
        } else if input.gp_dpad_down_just_pressed {
            Some((0.0, 1.0))
        } else if input.gp_dpad_left_just_pressed {
            Some((-1.0, 0.0))
        } else if input.gp_dpad_right_just_pressed {
            Some((1.0, 0.0))
        } else {
            None
        };

        if let Some((dx, dy)) = dpad_dir {
            self.snap_gamepad_cursor_in_direction(dx, dy);
        }

        input.mouse_pos = Some(self.gp_cursor_pos);
    }

    /// Centers or snaps `gp_cursor_pos` onto a sensible initial slot when opening a container.
    pub(crate) fn center_gamepad_cursor_for_container(&mut self) {
        if !self.is_gamepad_active {
            return;
        }
        let slot_idx = (self.player.selected_hotbar_slot as usize).min(9);
        let rect = match self.state {
            GameState::Inventory => {
                let layout =
                    InventoryLayout::new(self.width, self.height, self.crafting_table_open);
                let offset_y = if self.player.gamemode == GameMode::Creative {
                    if self.player.creative_tab < CREATIVE_TABS.len() - 1 {
                        242
                    } else {
                        276
                    }
                } else {
                    295
                };
                layout.hotbar_grid(offset_y).slot(slot_idx)
            }
            GameState::Chest { .. } => ChestLayout::new(self.width, self.height)
                .hotbar_grid()
                .slot(slot_idx),
            GameState::Furnace { .. } => FurnaceLayout::new(self.width, self.height)
                .hotbar_grid()
                .slot(slot_idx),
            _ => Rect::new(self.width as i32 / 2, self.height as i32 / 2, 0, 0),
        };
        self.gp_cursor_pos = (
            rect.x as f32 + rect.w as f32 * 0.5,
            rect.y as f32 + rect.h as f32 * 0.5,
        );
    }

    /// Draws the software pointer for gamepad-driven 2D screens that do not draw one internally.
    pub(super) fn render_gamepad_software_cursor(&mut self) {
        if !self.is_gamepad_active || !self.state_uses_gamepad_cursor() {
            return;
        }
        // `Inventory` already renders `draw_cursor_pointer` inside `draw_inventory`.
        if matches!(self.state, GameState::Inventory) || self.rebinding_target.is_some() {
            return;
        }
        let (cx, cy) = self.gp_cursor_pos;
        draw_cursor_pointer(
            self.renderer.pixel_buffer_mut(),
            self.width,
            self.height,
            cx as i32,
            cy as i32,
        );
    }

    fn state_uses_gamepad_cursor(&self) -> bool {
        matches!(
            self.state,
            GameState::Inventory
                | GameState::Chest { .. }
                | GameState::Furnace { .. }
                | GameState::VillagerTrade { .. }
                | GameState::WorldMap
                | GameState::MultiplayerMenu
                | GameState::ControlsRebind(_)
                | GameState::ScriptModal
        )
    }

    fn snap_gamepad_cursor_in_direction(&mut self, dir_x: f32, dir_y: f32) {
        if matches!(self.state, GameState::Inventory)
            && self.creative_search_focused
            && dir_x.abs() > 0.5
        {
            return;
        }
        if matches!(self.state, GameState::ControlsRebind(_)) && self.rebinding_target.is_some() {
            return;
        }

        let mut targets = Vec::with_capacity(64);
        match self.state {
            GameState::Inventory => self.collect_inventory_snap_points(&mut targets),
            GameState::Chest { .. } => {
                let layout = ChestLayout::new(self.width, self.height);
                push_grid_centers(&mut targets, layout.chest_grid(), 27);
                push_grid_centers(&mut targets, layout.main_grid(), 27);
                push_grid_centers(&mut targets, layout.hotbar_grid(), 10);
            }
            GameState::Furnace { .. } => {
                let layout = FurnaceLayout::new(self.width, self.height);
                push_rect_center(&mut targets, layout.input_rect());
                push_rect_center(&mut targets, layout.fuel_rect());
                push_rect_center(&mut targets, layout.output_rect());
                push_grid_centers(&mut targets, layout.main_grid(), 27);
                push_grid_centers(&mut targets, layout.hotbar_grid(), 10);
            }
            GameState::MultiplayerMenu => {
                let defaults = crate::features::net::DEFAULT_SERVERS;
                let lan_len = self
                    .lan_discovery
                    .servers
                    .iter()
                    .filter(|lan| !defaults.iter().any(|def| def.addr() == lan.addr()))
                    .count();
                let visible_len = (defaults.len() + lan_len).min(crate::ui::MAX_LAN_SERVERS_DISPLAY);
                for (i, &(x, y, w, h)) in self.multiplayer_menu_rects.iter().enumerate() {
                    if i >= 6 && (i - 6) >= visible_len {
                        continue;
                    }
                    if w > 0 && h > 0 {
                        targets.push((x as f32 + w as f32 * 0.5, y as f32 + h as f32 * 0.5));
                    }
                }
            }
            GameState::ControlsRebind(_) => {
                let layout = ControlsRebindLayout::new(self.width, self.height);
                let filtered = crate::features::ui::controls_ui::filter_actions(
                    &self.rebind_search,
                    &self.controls.config,
                    self.settings.language,
                );
                let cx = self.width as i32 / 2;
                let first_row = layout.row_buttons(cx, 0).1;
                let last_vis = VISIBLE_REBIND_ROWS.saturating_sub(1);
                let last_row = layout.row_buttons(cx, last_vis).1;
                if dir_y < -0.5
                    && self.gp_cursor_pos.1 <= (first_row.1 + first_row.3) as f32
                    && self.rebind_scroll > 0
                {
                    self.rebind_scroll -= 1;
                    return;
                }
                let max_scroll = filtered.len().saturating_sub(VISIBLE_REBIND_ROWS);
                if dir_y > 0.5
                    && self.gp_cursor_pos.1 >= last_row.1 as f32
                    && self.rebind_scroll < max_scroll
                {
                    self.rebind_scroll += 1;
                    return;
                }
                for &(x, y, w, h) in &[layout.search_box, layout.reset_all_btn, layout.back_btn] {
                    targets.push((x as f32 + w as f32 * 0.5, y as f32 + h as f32 * 0.5));
                }
                for row_idx in 0..VISIBLE_REBIND_ROWS {
                    if self.rebind_scroll + row_idx >= filtered.len() {
                        break;
                    }
                    let (k_btn, gp_btn, rst_btn) = layout.row_buttons(cx, row_idx);
                    for &(x, y, w, h) in &[k_btn, gp_btn, rst_btn] {
                        targets.push((x as f32 + w as f32 * 0.5, y as f32 + h as f32 * 0.5));
                    }
                }
            }
            GameState::ScriptModal => {
                if let Some(ref modal) = self.script_modal {
                    targets.extend(modal.snap_targets(self.width, self.height));
                }
            }
            _ => return,
        }

        if let Some(next_pt) = find_best_snap_target(self.gp_cursor_pos, (dir_x, dir_y), &targets) {
            self.gp_cursor_pos = next_pt;
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.35, 1.25);
        }
    }

    fn collect_inventory_snap_points(&self, targets: &mut Vec<(f32, f32)>) {
        let layout = InventoryLayout::new(self.width, self.height, self.crafting_table_open);
        if self.player.gamemode == GameMode::Creative {
            push_grid_centers(targets, layout.creative_tabs_grid(), CREATIVE_TABS.len());
            if self.player.creative_tab < CREATIVE_TABS.len() - 1 {
                push_rect_center(targets, layout.creative_search_rect());
                if !self.creative_search.trim().is_empty() {
                    push_rect_center(targets, layout.creative_search_clear_rect());
                }
                let blocks = filter_creative_blocks(self.player.creative_tab, &self.creative_search);
                let visible = blocks
                    .len()
                    .saturating_sub(self.player.creative_scroll * 9)
                    .min(36);
                push_grid_centers(targets, layout.creative_items_grid(), visible);
                push_grid_centers(targets, layout.hotbar_grid(242), 10);
                push_rect_center(targets, layout.trash_rect(242));
            } else {
                push_grid_centers(targets, layout.armor_grid(22, 36), 4);
                push_rect_center(targets, Rect::new(layout.start_x + 82, layout.start_y + 114, 24, 24));
                push_grid_centers(targets, layout.crafting_2x2_grid(42), 4);
                push_rect_center(targets, Rect::new(layout.start_x + 350, layout.start_y + 60, 42, 42));
                push_grid_centers(targets, layout.main_grid(144), 27);
                push_grid_centers(targets, layout.hotbar_grid(276), 10);
                push_rect_center(targets, layout.trash_rect(276));
            }
            return;
        }

        push_grid_centers(targets, layout.hotbar_grid(295), 10);
        push_grid_centers(targets, layout.main_grid(160), 27);
        push_rect_center(targets, layout.recipe_book_toggle_rect());
        if self.crafting_table_open {
            push_grid_centers(targets, layout.crafting_3x3_grid(), 9);
            push_rect_center(targets, Rect::new(layout.start_x + 230, layout.start_y + 75, 42, 42));
            if self.recipe_book_open {
                push_rect_center(targets, layout.recipe_book_filter_rect());
                let unlocked = self.recipe_book.unlocked_recipe_indices(&self.achievements);
                let vis = unlocked.len().saturating_sub(self.recipe_book_scroll).min(5);
                push_grid_centers(targets, layout.recipe_book_rows_grid(), vis);
            } else {
                push_grid_centers(targets, layout.armor_grid(300, 34), 4);
                push_rect_center(targets, Rect::new(layout.start_x + 360, layout.start_y + 112, 24, 24));
            }
        } else {
            if self.recipe_book_open {
                push_rect_center(targets, layout.recipe_book_filter_rect());
                let unlocked = self.recipe_book.unlocked_recipe_indices(&self.achievements);
                let vis = unlocked
                    .into_iter()
                    .filter(|&i| {
                        self.recipe_book
                            .recipes()
                            .get(i)
                            .is_some_and(|r| r.width <= 2 && r.height <= 2)
                    })
                    .count()
                    .saturating_sub(self.recipe_book_scroll)
                    .min(5);
                push_grid_centers(targets, layout.recipe_book_rows_grid(), vis);
            } else {
                push_grid_centers(targets, layout.armor_grid(18, 34), 4);
                push_rect_center(targets, Rect::new(layout.start_x + 78, layout.start_y + 112, 24, 24));
            }
            push_grid_centers(targets, layout.crafting_2x2_grid(48), 4);
            push_rect_center(targets, Rect::new(layout.start_x + 350, layout.start_y + 68, 42, 42));
        }
    }
}

fn push_rect_center(out: &mut Vec<(f32, f32)>, r: Rect) {
    out.push((r.x as f32 + r.w as f32 * 0.5, r.y as f32 + r.h as f32 * 0.5));
}

fn push_grid_centers(out: &mut Vec<(f32, f32)>, grid: Grid, count: usize) {
    for i in 0..count {
        push_rect_center(out, grid.slot(i));
    }
}

fn find_best_snap_target(
    origin: (f32, f32),
    dir: (f32, f32),
    candidates: &[(f32, f32)],
) -> Option<(f32, f32)> {
    let mut best_cone: Option<(f32, (f32, f32))> = None;
    let mut best_half: Option<(f32, (f32, f32))> = None;

    for &(cx, cy) in candidates {
        let vx = cx - origin.0;
        let vy = cy - origin.1;
        let primary = vx * dir.0 + vy * dir.1;
        if primary < 6.0 {
            continue;
        }
        let perp = (vx * dir.1 - vy * dir.0).abs();
        let score = primary + perp * 2.35;
        if perp <= primary * 1.35 {
            if best_cone.map_or(true, |(b, _)| score < b) {
                best_cone = Some((score, (cx, cy)));
            }
        }
        let fallback_score = primary * 1.4 + perp * 0.85;
        if best_half.map_or(true, |(b, _)| fallback_score < b) {
            best_half = Some((fallback_score, (cx, cy)));
        }
    }

    best_cone.or(best_half).map(|(_, pt)| pt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::CameraPerspective;
    use crate::features::blocks::BlockId;
    use crate::features::player::ItemStack;

    #[test]
    fn dpad_snaps_between_slots_and_rt_quick_moves_stack() {
        let mut app = RustCraftApp::new(960, 540, "software", 42);
        app.enter_superflat_local_session(42, GameMode::Survival);
        app.player.inventory.hotbar[0] = Some(ItemStack::new(BlockId::Dirt, 16));
        app.player.selected_hotbar_slot = 0;
        app.sync_authoritative_local_inventory();

        // Press Y (North) on gamepad to open inventory -> cursor snaps to Hotbar(0)
        let open_inv = InputState {
            gp_connected: true,
            gp_btn_north: true,
            gp_north_just_pressed: true,
            is_mouse_captured: true,
            ..Default::default()
        };
        app.update_and_render(0.016, &open_inv);
        assert!(matches!(app.state, GameState::Inventory));
        assert!(app.is_gamepad_active);

        let start_pos = app.gp_cursor_pos;
        // D-Pad Right snaps to Hotbar(1)
        let snap_right = InputState {
            gp_connected: true,
            gp_dpad_right: true,
            gp_dpad_right_just_pressed: true,
            ..Default::default()
        };
        app.update_and_render(0.016, &snap_right);
        assert!(app.gp_cursor_pos.0 > start_pos.0 + 20.0);

        // Snap back Left to Hotbar(0) and press RT to quick-move stack into Main inventory
        let snap_left_and_rt = InputState {
            gp_connected: true,
            gp_dpad_left: true,
            gp_dpad_left_just_pressed: true,
            gp_right_trigger: 1.0,
            gp_right_trigger_just_pressed: true,
            ..Default::default()
        };
        app.update_and_render(0.016, &snap_left_and_rt);
        assert!(app.player.inventory.hotbar[0].is_none());
        assert_eq!(app.player.inventory.main[0].map(|s| s.count), Some(16));
    }

    #[test]
    fn gamepad_dpad_up_cycles_camera_and_select_toggles_worldmap() {
        let mut app = RustCraftApp::new(960, 540, "software", 99);
        app.enter_superflat_local_session(99, GameMode::Survival);
        assert_eq!(app.camera_perspective, CameraPerspective::FirstPerson);

        let dpad_up = InputState {
            gp_connected: true,
            gp_dpad_up: true,
            gp_dpad_up_just_pressed: true,
            is_mouse_captured: true,
            ..Default::default()
        };
        app.update_and_render(0.016, &dpad_up);
        assert_eq!(app.camera_perspective, CameraPerspective::ThirdPersonBack);

        let open_map = InputState {
            gp_connected: true,
            gp_btn_select: true,
            gp_select_just_pressed: true,
            is_mouse_captured: true,
            ..Default::default()
        };
        app.update_and_render(0.016, &open_map);
        assert!(matches!(app.state, GameState::WorldMap));

        let close_map = InputState {
            gp_connected: true,
            gp_btn_east: true,
            gp_east_just_pressed: true,
            ..Default::default()
        };
        app.update_and_render(0.016, &close_map);
        assert!(matches!(app.state, GameState::Playing));
    }
}
