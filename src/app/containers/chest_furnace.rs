//! Interakcja z kontenerami skrzyni (`Chest`) i pieca (`Furnace`) w `RustCraftApp`.

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::player::{GameMode, Inventory, ItemStack};
use crate::features::ui::{
    draw_chest_ui, draw_furnace_ui, ChestLayout, ChestSlotTarget, FurnaceLayout, FurnaceSlotTarget,
};
use crate::features::world::{fuel_burn_time, ChestData, FurnaceData};

use crate::app::{AppOutput, GameState, InputState, RustCraftApp};

impl RustCraftApp {
    fn handle_chest_player_slot_click(
        slot: &mut Option<ItemStack>,
        held_item: &mut Option<ItemStack>,
        chest: &mut ChestData,
        click_left: bool,
        click_right: bool,
        shift_held: bool,
    ) {
        if click_left {
            if shift_held {
                if let Some(st) = slot.take() {
                    let rem = chest.add_stack(st);
                    if rem > 0 {
                        *slot = Some(ItemStack::with_durability(st.block, rem, st.durability));
                    }
                }
            } else {
                Inventory::handle_slot_left_click(slot, held_item);
            }
        } else if click_right {
            Inventory::handle_slot_right_click(slot, held_item);
        }
    }

    fn handle_furnace_player_slot_click(
        slot: &mut Option<ItemStack>,
        held_item: &mut Option<ItemStack>,
        furnace: &mut FurnaceData,
        click_left: bool,
        click_right: bool,
        shift_held: bool,
    ) {
        if click_left {
            if shift_held {
                if let Some(mut item) = slot.take() {
                    if fuel_burn_time(item.block).is_some() {
                        if let Some(fuel) = &mut furnace.fuel {
                            if fuel.block == item.block && item.block.max_durability() == 0 && fuel.count < 64 {
                                let to_add = item.count.min(64 - fuel.count);
                                fuel.count += to_add;
                                item.count -= to_add;
                            }
                        } else {
                            furnace.fuel = Some(item);
                            item.count = 0;
                        }
                    }
                    if item.count > 0 {
                        if let Some(inp) = &mut furnace.input {
                            if inp.block == item.block && item.block.max_durability() == 0 && inp.count < 64 {
                                let to_add = item.count.min(64 - inp.count);
                                inp.count += to_add;
                                item.count -= to_add;
                            }
                        } else if furnace.input.is_none() {
                            furnace.input = Some(item);
                            item.count = 0;
                        }
                    }
                    if item.count > 0 {
                        *slot = Some(item);
                    }
                }
            } else {
                Inventory::handle_slot_left_click(slot, held_item);
            }
        } else if click_right {
            Inventory::handle_slot_right_click(slot, held_item);
        }
    }

    pub(crate) fn update_and_render_chest(
        &mut self,
        dt: f32,
        input: &InputState,
        pos: IVec3,
        out: &mut AppOutput,
    ) {
        if self.world.get_block(pos) != BlockId::Chest {
            self.close_destroyed_container(out);
            return;
        }
        let mouse_pos = input.mouse_pos;
        let left_down = input.mouse_left;
        let right_down = input.mouse_right;
        let close_clicked = left_down
            && !self.prev_left_down
            && mouse_pos.is_some_and(|(mx, my)| {
                ChestLayout::new(self.renderer.width, self.renderer.height)
                    .close_hit_test(mx as i32, my as i32)
            });

        self.world.update_chest_animations(dt, Some(pos));
        self.cycle_hotbar_scroll(input);

        if close_clicked || self.is_close_container_pressed(input) {
            self.finalize_container_close(1, pos, out);
            crate::log_info!("MENU", "Closed chest container, returning to Playing");
            self.audio
                .play_sound(crate::audio::SoundId::ChestClose, 0.8, 1.0);
            self.render_menu_world_backdrop();
            return;
        }

        let layout = ChestLayout::new(self.renderer.width, self.renderer.height);
        let hovered_target =
            mouse_pos.and_then(|(mx, my)| layout.find_slot_at(mx as i32, my as i32));

        let quick_move = input.gp_right_trigger_just_pressed;
        let shift_held = input.key_shift || input.gp_left_trigger > 0.35 || quick_move;
        let click_left =
            (left_down && !self.prev_left_down) || input.gp_south_just_pressed || quick_move;
        let click_right = (!self.prev_right_down && right_down) || input.gp_west_just_pressed;

        let dim = self.world.active_dimension.to_u8();
        let synced = self.waiting_initial_container_sync != Some((dim, pos));
        let mut container_dirty = false;
        for i in 0..10 {
            if synced && input.key_digits[i] && !self.prev_key_digits[i] {
                if let Some(target) = hovered_target {
                    let chest = self.world.get_or_create_chest(pos);
                    match target {
                        ChestSlotTarget::Chest(idx) => {
                            std::mem::swap(
                                &mut chest.items[idx],
                                &mut self.player.inventory.hotbar[i],
                            );
                        }
                        ChestSlotTarget::Main(idx) => {
                            std::mem::swap(
                                &mut self.player.inventory.main[idx],
                                &mut self.player.inventory.hotbar[i],
                            );
                        }
                        ChestSlotTarget::Hotbar(idx) => {
                            self.player.inventory.hotbar.swap(i, idx);
                        }
                    }
                    container_dirty = true;
                }
            }
        }

        if synced && (click_left || click_right) {
            if let Some(target) = hovered_target {
                let chest = self.world.get_or_create_chest(pos);
                container_dirty = true;
                self.audio
                    .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                match target {
                    ChestSlotTarget::Chest(idx) => {
                        if click_left {
                            if shift_held {
                                if let Some(st) = chest.items[idx].take() {
                                    let rem = self.player.inventory.add_stack(st);
                                    if rem > 0 {
                                        chest.items[idx] = Some(ItemStack::with_durability(st.block, rem, st.durability));
                                    }
                                }
                            } else {
                                Inventory::handle_slot_left_click(
                                    &mut chest.items[idx],
                                    &mut self.player.inventory.held_item,
                                );
                            }
                        } else if click_right {
                            Inventory::handle_slot_right_click(
                                &mut chest.items[idx],
                                &mut self.player.inventory.held_item,
                            );
                        }
                    }
                    ChestSlotTarget::Main(idx) => {
                        Self::handle_chest_player_slot_click(
                            &mut self.player.inventory.main[idx],
                            &mut self.player.inventory.held_item,
                            chest,
                            click_left,
                            click_right,
                            shift_held,
                        );
                    }
                    ChestSlotTarget::Hotbar(idx) => {
                        Self::handle_chest_player_slot_click(
                            &mut self.player.inventory.hotbar[idx],
                            &mut self.player.inventory.held_item,
                            chest,
                            click_left,
                            click_right,
                            shift_held,
                        );
                    }
                }
            } else if !close_clicked
                && self.player.inventory.held_item.is_some()
                && mouse_pos
                    .is_some_and(|(mx, my)| !layout.panel_rect().contains_point(mx as i32, my as i32))
            {
                self.drop_held_cursor_item(click_left, false);
            }
        }

        if container_dirty {
            self.container_dirty = true;
            self.send_container_sync_if_mp(1, pos);
        }

        self.render_menu_world_backdrop();
        let chest = self.world.get_or_create_chest(pos);
        draw_chest_ui(
            &mut self.renderer.color_buffer,
            self.renderer.width,
            self.renderer.height,
            chest,
            &self.player,
            mouse_pos,
        );
    }

    pub(crate) fn update_and_render_furnace(
        &mut self,
        dt: f32,
        input: &InputState,
        pos: IVec3,
        out: &mut AppOutput,
    ) {
        if !matches!(
            self.world.get_block(pos),
            BlockId::Furnace | BlockId::FurnaceLit
        ) {
            self.close_destroyed_container(out);
            return;
        }
        let mouse_pos = input.mouse_pos;
        let left_down = input.mouse_left;
        let right_down = input.mouse_right;
        let close_clicked = left_down
            && !self.prev_left_down
            && mouse_pos.is_some_and(|(mx, my)| {
                FurnaceLayout::new(self.renderer.width, self.renderer.height)
                    .close_hit_test(mx as i32, my as i32)
            });

        self.world.update_chest_animations(dt, None);
        self.cycle_hotbar_scroll(input);

        if close_clicked || self.is_close_container_pressed(input) {
            self.finalize_container_close(2, pos, out);
            crate::log_info!("MENU", "Closed furnace container, returning to Playing");
            self.render_menu_world_backdrop();
            return;
        }

        let layout = FurnaceLayout::new(self.renderer.width, self.renderer.height);
        let hovered_target =
            mouse_pos.and_then(|(mx, my)| layout.find_slot_at(mx as i32, my as i32));

        let quick_move = input.gp_right_trigger_just_pressed;
        let shift_held = input.key_shift || input.gp_left_trigger > 0.35 || quick_move;
        let click_left =
            (left_down && !self.prev_left_down) || input.gp_south_just_pressed || quick_move;
        let click_right = (!self.prev_right_down && right_down) || input.gp_west_just_pressed;

        let dim = self.world.active_dimension.to_u8();
        let synced = self.waiting_initial_container_sync != Some((dim, pos));
        let mut container_dirty = false;
        for i in 0..10 {
            if synced && input.key_digits[i] && !self.prev_key_digits[i] {
                if let Some(target) = hovered_target {
                    let furnace = self.world.get_or_create_furnace(pos);
                    match target {
                        FurnaceSlotTarget::Input => {
                            std::mem::swap(
                                &mut furnace.input,
                                &mut self.player.inventory.hotbar[i],
                            );
                        }
                        FurnaceSlotTarget::Fuel => {
                            std::mem::swap(&mut furnace.fuel, &mut self.player.inventory.hotbar[i]);
                        }
                        FurnaceSlotTarget::Output => {
                            if let Some(out_stack) = furnace.output.take() {
                                let rem = self.player.inventory.add_stack(out_stack);
                                if rem > 0 {
                                    furnace.output = Some(ItemStack::with_durability(
                                        out_stack.block,
                                        rem,
                                        out_stack.durability,
                                    ));
                                }
                            }
                        }
                        FurnaceSlotTarget::Main(idx) => {
                            std::mem::swap(
                                &mut self.player.inventory.main[idx],
                                &mut self.player.inventory.hotbar[i],
                            );
                        }
                        FurnaceSlotTarget::Hotbar(idx) => {
                            self.player.inventory.hotbar.swap(i, idx);
                        }
                    }
                    container_dirty = true;
                }
            }
        }

        if synced && (click_left || click_right) {
            let mut furnace_smelted: Option<(BlockId, u8)> = None;
            if let Some(target) = hovered_target {
                let furnace = self.world.get_or_create_furnace(pos);
                container_dirty = true;
                self.audio
                    .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                match target {
                    FurnaceSlotTarget::Input => {
                        if click_left {
                            if shift_held {
                                if let Some(st) = furnace.input.take() {
                                    let rem = self.player.inventory.add_stack(st);
                                    if rem > 0 {
                                        furnace.input = Some(ItemStack::with_durability(st.block, rem, st.durability));
                                    }
                                }
                            } else {
                                Inventory::handle_slot_left_click(
                                    &mut furnace.input,
                                    &mut self.player.inventory.held_item,
                                );
                            }
                        } else if click_right {
                            Inventory::handle_slot_right_click(
                                &mut furnace.input,
                                &mut self.player.inventory.held_item,
                            );
                        }
                    }
                    FurnaceSlotTarget::Fuel => {
                        if click_left {
                            if shift_held {
                                if let Some(st) = furnace.fuel.take() {
                                    let rem = self.player.inventory.add_stack(st);
                                    if rem > 0 {
                                        furnace.fuel = Some(ItemStack::with_durability(st.block, rem, st.durability));
                                    }
                                }
                            } else {
                                Inventory::handle_slot_left_click(
                                    &mut furnace.fuel,
                                    &mut self.player.inventory.held_item,
                                );
                            }
                        } else if click_right {
                            Inventory::handle_slot_right_click(
                                &mut furnace.fuel,
                                &mut self.player.inventory.held_item,
                            );
                        }
                    }
                    FurnaceSlotTarget::Output => {
                        if click_left {
                            if shift_held {
                                if let Some(out_stack) = furnace.output.take() {
                                    let rem = self.player.inventory.add_stack(out_stack);
                                    let taken = out_stack.count.saturating_sub(rem);
                                    if taken > 0 {
                                        furnace_smelted = Some((out_stack.block, taken));
                                    }
                                    if rem > 0 {
                                        furnace.output = Some(ItemStack::with_durability(
                                            out_stack.block,
                                            rem,
                                            out_stack.durability,
                                        ));
                                    }
                                }
                            } else if let Some(out_stack) = &mut furnace.output {
                                let taken_block = out_stack.block;
                                let taken_count = out_stack.count;
                                let mut took = false;
                                if let Some(held) = &mut self.player.inventory.held_item {
                                    if held.block == out_stack.block
                                        && out_stack.block.max_durability() == 0
                                        && held.count + out_stack.count <= 64
                                    {
                                        held.count += out_stack.count;
                                        furnace.output = None;
                                        took = true;
                                    }
                                } else {
                                    self.player.inventory.held_item = furnace.output.take();
                                    took = true;
                                }
                                if took {
                                    furnace_smelted = Some((taken_block, taken_count));
                                }
                            }
                        }
                    }
                    FurnaceSlotTarget::Main(idx) => {
                        Self::handle_furnace_player_slot_click(
                            &mut self.player.inventory.main[idx],
                            &mut self.player.inventory.held_item,
                            furnace,
                            click_left,
                            click_right,
                            shift_held,
                        );
                    }
                    FurnaceSlotTarget::Hotbar(idx) => {
                        Self::handle_furnace_player_slot_click(
                            &mut self.player.inventory.hotbar[idx],
                            &mut self.player.inventory.held_item,
                            furnace,
                            click_left,
                            click_right,
                            shift_held,
                        );
                    }
                }
            } else if !close_clicked
                && self.player.inventory.held_item.is_some()
                && mouse_pos
                    .is_some_and(|(mx, my)| !layout.panel_rect().contains_point(mx as i32, my as i32))
            {
                self.drop_held_cursor_item(click_left, false);
            }
            if let Some((block, count)) = furnace_smelted {
                let q_smelt = self.quests.record_smelted(block, count);
                self.process_quest_completions(q_smelt);
            }
        }

        if container_dirty {
            self.container_dirty = true;
            self.send_container_sync_if_mp(2, pos);
        }

        self.render_menu_world_backdrop();
        let furnace = self.world.get_or_create_furnace(pos);
        draw_furnace_ui(
            &mut self.renderer.color_buffer,
            self.renderer.width,
            self.renderer.height,
            furnace,
            &self.player,
            mouse_pos,
        );
    }

    pub(crate) fn finalize_container_close(&mut self, kind: u8, pos: IVec3, out: &mut AppOutput) {
        let mut sync_on_close = self.container_dirty;
        let mut dropped = false;
        if self.player.gamemode == GameMode::Creative {
            self.player.inventory.held_item = None;
        } else if let Some(held) = self.player.inventory.held_item.take() {
            let rem = self.player.inventory.add_stack(held);
            if rem < held.count {
                sync_on_close = true;
            }
            if rem > 0 {
                let mut left = ItemStack::with_durability(held.block, rem, held.durability);
                if kind == 1 && self.waiting_initial_container_sync.is_none() {
                    let chest = self.world.get_or_create_chest(pos);
                    let rem2 = chest.add_stack(left);
                    if rem2 < rem {
                        sync_on_close = true;
                    }
                    left.count = rem2;
                }
                if left.count > 0 {
                    let forward = self.camera.forward().normalized();
                    let dim = self.world.active_dimension.to_u8();
                    self.send_session_drop_item(
                        dim,
                        self.camera.position,
                        forward * 4.0,
                        left.block.to_u8(),
                        left.count,
                    );
                    dropped = true;
                }
            }
        }
        self.player.inventory.held_item = None;
        if sync_on_close && !dropped {
            self.send_container_sync_if_mp(kind, pos);
        }
        self.container_dirty = false;
        self.waiting_initial_container_sync = None;
        self.state = GameState::Playing;
        out.request_capture_mouse = true;
    }

    pub(crate) fn close_destroyed_container(&mut self, out: &mut AppOutput) {
        if self.player.gamemode == GameMode::Creative {
            self.player.inventory.held_item = None;
        } else if let Some(held) = self.player.inventory.held_item.take() {
            let rem = self.player.inventory.add_stack(held);
            if rem > 0 {
                let forward = self.camera.forward().normalized();
                let dim = self.world.active_dimension.to_u8();
                self.send_session_drop_item(
                    dim,
                    self.camera.position,
                    forward * 4.0,
                    held.block.to_u8(),
                    rem,
                );
            }
        }
        self.player.inventory.held_item = None;
        self.container_dirty = false;
        self.waiting_initial_container_sync = None;
        self.pending_container_edits = 0;
        self.state = GameState::Playing;
        out.request_capture_mouse = true;
    }

    fn send_container_sync_if_mp(&mut self, kind: u8, pos: IVec3) {
        let dim = self.world.active_dimension.to_u8();
        let to_net = |stack: Option<ItemStack>| {
            stack.map(|s| crate::net::protocol::PlayerItemStack {
                block: s.block.to_u8(),
                count: s.count,
                durability: s.durability,
                meta_id: s.meta_id,
            })
        };
        let (chest, furnace) = match kind {
            1 => (
                self.world
                    .chests
                    .get(&pos)
                    .map(|c| crate::net::protocol::ChestSnapshot {
                        x: pos.x,
                        y: pos.y,
                        z: pos.z,
                        items: c.items.map(to_net),
                    }),
                None,
            ),
            2 => (
                None,
                self.world
                    .furnaces
                    .get(&pos)
                    .map(|f| crate::net::protocol::FurnaceSnapshot {
                        x: pos.x,
                        y: pos.y,
                        z: pos.z,
                        input: to_net(f.input),
                        fuel: to_net(f.fuel),
                        output: to_net(f.output),
                        burn_time_remaining: f.burn_time_remaining,
                        burn_time_total: f.burn_time_total,
                        cook_progress: f.cook_progress,
                    }),
            ),
            _ => return,
        };
        let inv = self.inventory_snapshot_from_player();
        self.pending_container_edits = self.pending_container_edits.saturating_add(1);
        self.send_session_container_action(
            self.container_rev,
            self.inventory_rev,
            dim,
            kind,
            pos.x,
            pos.y,
            pos.z,
            inv,
            chest,
            furnace,
        );
    }
}
