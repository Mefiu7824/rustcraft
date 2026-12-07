//! Interakcja z ekranem kontenerów skrzyni (`Chest`) i pieca (`Furnace`) w `RustCraftApp`.

use crate::core::controls::Action;
use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::player::{DragKind, GameMode, Inventory, ItemStack};
use crate::features::ui::{
    draw_chest_ui, draw_furnace_ui, ChestLayout, ChestSlotTarget, FurnaceLayout, FurnaceSlotTarget,
};
use crate::features::world::{ChestData, FurnaceData};

use super::gestures::{
    chest_slot_mut, furnace_slot_mut, gather_chest_into_cursor, gather_furnace_into_cursor,
    shift_move_furnace_player_slot, transfer_matching_stacks, ChestDragCtx, ContainerSlotKey,
    FurnaceDragCtx,
};
use crate::app::{AppOutput, GameState, InputState, RustCraftApp};

fn chest_target_to_key(target: ChestSlotTarget) -> ContainerSlotKey {
    match target {
        ChestSlotTarget::Chest(i) => ContainerSlotKey::Chest(i),
        ChestSlotTarget::Main(i) => ContainerSlotKey::Main(i),
        ChestSlotTarget::Hotbar(i) => ContainerSlotKey::Hotbar(i),
    }
}

fn chest_key_to_target(key: ContainerSlotKey) -> Option<ChestSlotTarget> {
    match key {
        ContainerSlotKey::Chest(i) => Some(ChestSlotTarget::Chest(i)),
        ContainerSlotKey::Main(i) => Some(ChestSlotTarget::Main(i)),
        ContainerSlotKey::Hotbar(i) => Some(ChestSlotTarget::Hotbar(i)),
        _ => None,
    }
}

fn chest_slot_and_held_mut<'a>(
    chest: &'a mut ChestData,
    inv: &'a mut Inventory,
    key: ContainerSlotKey,
) -> Option<(&'a mut Option<ItemStack>, &'a mut Option<ItemStack>)> {
    let slot = match key {
        ContainerSlotKey::Chest(i) => chest.items.get_mut(i)?,
        ContainerSlotKey::Main(i) => inv.main.get_mut(i)?,
        ContainerSlotKey::Hotbar(i) => inv.hotbar.get_mut(i)?,
        _ => return None,
    };
    Some((slot, &mut inv.held_item))
}

fn furnace_target_to_key(target: FurnaceSlotTarget) -> Option<ContainerSlotKey> {
    match target {
        FurnaceSlotTarget::Input => Some(ContainerSlotKey::FurnaceInput),
        FurnaceSlotTarget::Fuel => Some(ContainerSlotKey::FurnaceFuel),
        FurnaceSlotTarget::Output => None,
        FurnaceSlotTarget::Main(i) => Some(ContainerSlotKey::Main(i)),
        FurnaceSlotTarget::Hotbar(i) => Some(ContainerSlotKey::Hotbar(i)),
    }
}

fn furnace_key_to_target(key: ContainerSlotKey) -> Option<FurnaceSlotTarget> {
    match key {
        ContainerSlotKey::FurnaceInput => Some(FurnaceSlotTarget::Input),
        ContainerSlotKey::FurnaceFuel => Some(FurnaceSlotTarget::Fuel),
        ContainerSlotKey::Main(i) => Some(FurnaceSlotTarget::Main(i)),
        ContainerSlotKey::Hotbar(i) => Some(FurnaceSlotTarget::Hotbar(i)),
        _ => None,
    }
}

fn furnace_slot_and_held_mut<'a>(
    furnace: &'a mut FurnaceData,
    inv: &'a mut Inventory,
    key: ContainerSlotKey,
) -> Option<(&'a mut Option<ItemStack>, &'a mut Option<ItemStack>)> {
    let slot = match key {
        ContainerSlotKey::FurnaceInput => &mut furnace.input,
        ContainerSlotKey::FurnaceFuel => &mut furnace.fuel,
        ContainerSlotKey::Main(i) => inv.main.get_mut(i)?,
        ContainerSlotKey::Hotbar(i) => inv.hotbar.get_mut(i)?,
        _ => return None,
    };
    Some((slot, &mut inv.held_item))
}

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
                        *slot = Some(ItemStack::with_meta(st.block, rem, st.durability, st.meta_id));
                    }
                }
            } else {
                Inventory::handle_slot_left_click(slot, held_item);
            }
        } else if click_right {
            Inventory::handle_slot_right_click(slot, held_item);
        }
    }

    fn apply_chest_primary_click(
        target: ChestSlotTarget,
        chest: &mut ChestData,
        inv: &mut Inventory,
        click_left: bool,
        click_right: bool,
        shift_held: bool,
    ) {
        match target {
            ChestSlotTarget::Chest(idx) => {
                if click_left {
                    if shift_held {
                        if let Some(st) = chest.items[idx].take() {
                            let rem = inv.add_stack(st);
                            if rem > 0 {
                                chest.items[idx] = Some(ItemStack::with_meta(
                                    st.block,
                                    rem,
                                    st.durability,
                                    st.meta_id,
                                ));
                            }
                        }
                    } else {
                        Inventory::handle_slot_left_click(&mut chest.items[idx], &mut inv.held_item);
                    }
                } else if click_right {
                    Inventory::handle_slot_right_click(&mut chest.items[idx], &mut inv.held_item);
                }
            }
            ChestSlotTarget::Main(idx) => {
                Self::handle_chest_player_slot_click(
                    &mut inv.main[idx],
                    &mut inv.held_item,
                    chest,
                    click_left,
                    click_right,
                    shift_held,
                );
            }
            ChestSlotTarget::Hotbar(idx) => {
                Self::handle_chest_player_slot_click(
                    &mut inv.hotbar[idx],
                    &mut inv.held_item,
                    chest,
                    click_left,
                    click_right,
                    shift_held,
                );
            }
        }
    }

    fn apply_furnace_primary_click(
        target: FurnaceSlotTarget,
        furnace: &mut FurnaceData,
        inv: &mut Inventory,
        click_left: bool,
        click_right: bool,
        shift_held: bool,
    ) -> Option<(BlockId, u8)> {
        let mut smelted = None;
        match target {
            FurnaceSlotTarget::Input => {
                if click_left {
                    if shift_held {
                        if let Some(st) = furnace.input.take() {
                            let rem = inv.add_stack(st);
                            if rem > 0 {
                                furnace.input = Some(ItemStack::with_meta(
                                    st.block,
                                    rem,
                                    st.durability,
                                    st.meta_id,
                                ));
                            }
                        }
                    } else {
                        Inventory::handle_slot_left_click(&mut furnace.input, &mut inv.held_item);
                    }
                } else if click_right {
                    Inventory::handle_slot_right_click(&mut furnace.input, &mut inv.held_item);
                }
            }
            FurnaceSlotTarget::Fuel => {
                if click_left {
                    if shift_held {
                        if let Some(st) = furnace.fuel.take() {
                            let rem = inv.add_stack(st);
                            if rem > 0 {
                                furnace.fuel = Some(ItemStack::with_meta(
                                    st.block,
                                    rem,
                                    st.durability,
                                    st.meta_id,
                                ));
                            }
                        }
                    } else {
                        Inventory::handle_slot_left_click(&mut furnace.fuel, &mut inv.held_item);
                    }
                } else if click_right {
                    Inventory::handle_slot_right_click(&mut furnace.fuel, &mut inv.held_item);
                }
            }
            FurnaceSlotTarget::Output => {
                if click_left {
                    if shift_held {
                        if let Some(out_stack) = furnace.output.take() {
                            let rem = inv.add_stack(out_stack);
                            let taken = out_stack.count.saturating_sub(rem);
                            if taken > 0 {
                                smelted = Some((out_stack.block, taken));
                            }
                            if rem > 0 {
                                furnace.output = Some(ItemStack::with_meta(
                                    out_stack.block,
                                    rem,
                                    out_stack.durability,
                                    out_stack.meta_id,
                                ));
                            }
                        }
                    } else if let Some(out_stack) = &mut furnace.output {
                        let taken_block = out_stack.block;
                        let taken_count = out_stack.count;
                        let mut took = false;
                        if let Some(held) = &mut inv.held_item {
                            if held.block == out_stack.block
                                && held.meta_id == out_stack.meta_id
                                && out_stack.block.max_durability() == 0
                                && held.count + out_stack.count <= 64
                            {
                                held.count += out_stack.count;
                                furnace.output = None;
                                took = true;
                            }
                        } else {
                            inv.held_item = furnace.output.take();
                            took = true;
                        }
                        if took {
                            smelted = Some((taken_block, taken_count));
                        }
                    }
                }
            }
            FurnaceSlotTarget::Main(idx) => {
                if click_left {
                    if shift_held {
                        let _ = shift_move_furnace_player_slot(false, idx, inv, furnace);
                    } else {
                        Inventory::handle_slot_left_click(&mut inv.main[idx], &mut inv.held_item);
                    }
                } else if click_right {
                    Inventory::handle_slot_right_click(&mut inv.main[idx], &mut inv.held_item);
                }
            }
            FurnaceSlotTarget::Hotbar(idx) => {
                if click_left {
                    if shift_held {
                        let _ = shift_move_furnace_player_slot(true, idx, inv, furnace);
                    } else {
                        Inventory::handle_slot_left_click(&mut inv.hotbar[idx], &mut inv.held_item);
                    }
                } else if click_right {
                    Inventory::handle_slot_right_click(&mut inv.hotbar[idx], &mut inv.held_item);
                }
            }
        }
        smelted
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
        self.container_gestures.tick(dt);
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
        let mouse_left_just = left_down && !self.prev_left_down;
        let gp_left_just = input.gp_south_just_pressed || quick_move;
        let is_right_active = right_down || input.gp_btn_west;
        let click_right = (!self.prev_right_down && right_down) || input.gp_west_just_pressed;

        let dim = self.world.active_dimension.to_u8();
        let synced = self.waiting_initial_container_sync != Some((dim, pos));
        let mut container_dirty = false;
        let mut pending_cursor_drop_all: Option<bool> = None;

        if synced {
            if self.controls.is_just_pressed(Action::DropItem) {
                if self.player.inventory.held_item.is_some() {
                    pending_cursor_drop_all = Some(input.key_ctrl);
                } else if let Some(target) = hovered_target {
                    let chest = self.world.get_or_create_chest(pos);
                    let key = chest_target_to_key(target);
                    if let Some((slot, held)) =
                        chest_slot_and_held_mut(chest, &mut self.player.inventory, key)
                    {
                        if let Some(st) = slot {
                            let take_count = if input.key_ctrl { st.count } else { 1 };
                            *held = Some(ItemStack::with_meta(
                                st.block,
                                take_count,
                                st.durability,
                                st.meta_id,
                            ));
                            if st.count > take_count {
                                st.count -= take_count;
                            } else {
                                *slot = None;
                            }
                            container_dirty = true;
                            pending_cursor_drop_all = Some(true);
                        }
                    }
                }
            }

            if (input.key_f && !self.prev_f_down) || input.gp_l3_just_pressed {
                if let Some(target) = hovered_target {
                    let chest = self.world.get_or_create_chest(pos);
                    match target {
                        ChestSlotTarget::Chest(idx) => {
                            std::mem::swap(&mut chest.items[idx], &mut self.player.inventory.offhand);
                        }
                        ChestSlotTarget::Main(idx) => {
                            std::mem::swap(
                                &mut self.player.inventory.main[idx],
                                &mut self.player.inventory.offhand,
                            );
                        }
                        ChestSlotTarget::Hotbar(idx) => {
                            std::mem::swap(
                                &mut self.player.inventory.hotbar[idx],
                                &mut self.player.inventory.offhand,
                            );
                        }
                    }
                    container_dirty = true;
                }
            }

            for i in 0..10 {
                if input.key_digits[i] && !self.prev_key_digits[i] {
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
        }

        if container_dirty {
            self.container_dirty = true;
            self.send_container_sync_if_mp(1, pos);
            container_dirty = false;
        }
        if let Some(drop_all) = pending_cursor_drop_all {
            self.drop_held_cursor_item(drop_all, false);
        }

        // Creative ŚPM: klonowanie i dragowanie pełnych stosów.
        if !input.mouse_middle && self.container_gestures.drag.kind() == Some(DragKind::MiddleClone)
        {
            self.container_gestures.drag.clear();
        }
        if synced && self.player.gamemode == GameMode::Creative && input.mouse_middle {
            let middle_just = !self.prev_middle_down;
            if let Some(target) = hovered_target {
                let key = chest_target_to_key(target);
                let chest = self.world.get_or_create_chest(pos);
                if middle_just && self.player.inventory.held_item.is_none() {
                    if let Some((slot, held)) =
                        chest_slot_and_held_mut(chest, &mut self.player.inventory, key)
                    {
                        if let Some(st) = *slot {
                            *held = Some(Inventory::clone_full_stack(st));
                            container_dirty = true;
                            self.audio
                                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                        }
                    }
                } else if let Some(held_tpl) = self.player.inventory.held_item {
                    if let Some((slot, _)) =
                        chest_slot_and_held_mut(chest, &mut self.player.inventory, key)
                    {
                        if self.container_gestures.drag.step_middle_clone(key, slot, held_tpl) {
                            container_dirty = true;
                        }
                    }
                }
            }
        }

        // PPM / PPM-drag.
        if !is_right_active && self.container_gestures.drag.kind() == Some(DragKind::RightSingle) {
            self.container_gestures.drag.clear();
        }
        if synced && is_right_active {
            if let Some(target) = hovered_target {
                let key = chest_target_to_key(target);
                let chest = self.world.get_or_create_chest(pos);
                if let Some((slot, held)) =
                    chest_slot_and_held_mut(chest, &mut self.player.inventory, key)
                {
                    if click_right {
                        if held.is_none() {
                            Inventory::handle_slot_right_click(slot, held);
                            container_dirty = true;
                            self.audio
                                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                        } else if self.container_gestures.drag.step_right_single(key, slot, held) {
                            container_dirty = true;
                            self.audio
                                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                        }
                    } else if self.container_gestures.drag.kind() == Some(DragKind::RightSingle)
                        && self.container_gestures.drag.step_right_single(key, slot, held)
                    {
                        container_dirty = true;
                    }
                }
            }
        }

        // LPM-drag (`LeftSplit`) + Double-click gather + Shift+2×LPM.
        if synced && !left_down && self.container_gestures.drag.kind() == Some(DragKind::LeftSplit)
        {
            if let Some(single_key) = self.container_gestures.drag.finish_left_split() {
                if let Some(target) = chest_key_to_target(single_key) {
                    let chest = self.world.get_or_create_chest(pos);
                    Self::apply_chest_primary_click(
                        target,
                        chest,
                        &mut self.player.inventory,
                        true,
                        false,
                        false,
                    );
                    container_dirty = true;
                    self.audio
                        .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                }
            }
        } else if synced
            && left_down
            && self.container_gestures.drag.kind() == Some(DragKind::LeftSplit)
        {
            if let Some(target) = hovered_target {
                let key = chest_target_to_key(target);
                let mut held = self.player.inventory.held_item;
                let mut ctx = ChestDragCtx {
                    chest: self.world.get_or_create_chest(pos),
                    inv: &mut self.player.inventory,
                };
                if self
                    .container_gestures
                    .drag
                    .step_left_split(key, &mut held, &mut ctx, chest_slot_mut)
                {
                    container_dirty = true;
                    if self.container_gestures.drag.visited_len() > 1 {
                        self.container_gestures.clicks.clear();
                    }
                }
                self.player.inventory.held_item = held;
            }
        }

        let mut handled_left_gesture = false;
        if synced && mouse_left_just {
            if let Some(target) = hovered_target {
                let key = chest_target_to_key(target);
                let now = self.container_gestures.clock_secs;
                if shift_held {
                    if let Some((block, meta_id, region)) =
                        self.container_gestures.clicks.check_shift_double(now, key)
                    {
                        let chest = self.world.get_or_create_chest(pos);
                        let moved = match region {
                            2 => transfer_matching_stacks(
                                &mut chest.items,
                                &mut self.player.inventory.hotbar,
                                block,
                                meta_id,
                            ) | transfer_matching_stacks(
                                &mut chest.items,
                                &mut self.player.inventory.main,
                                block,
                                meta_id,
                            ),
                            0 | 1 => {
                                transfer_matching_stacks(
                                    &mut self.player.inventory.hotbar,
                                    &mut chest.items,
                                    block,
                                    meta_id,
                                ) | transfer_matching_stacks(
                                    &mut self.player.inventory.main,
                                    &mut chest.items,
                                    block,
                                    meta_id,
                                )
                            }
                            _ => false,
                        };
                        if moved {
                            container_dirty = true;
                        }
                        self.audio
                            .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                        handled_left_gesture = true;
                    } else {
                        let chest = self.world.get_or_create_chest(pos);
                        let info = match target {
                            ChestSlotTarget::Hotbar(i) => {
                                self.player.inventory.hotbar[i].map(|s| (0u8, s))
                            }
                            ChestSlotTarget::Main(i) => {
                                self.player.inventory.main[i].map(|s| (1u8, s))
                            }
                            ChestSlotTarget::Chest(i) => chest.items[i].map(|s| (2u8, s)),
                        };
                        if let Some((region, st)) = info {
                            self.container_gestures.clicks.record_shift(
                                now,
                                key,
                                st.block,
                                st.meta_id,
                                region,
                            );
                        }
                    }
                } else if self.container_gestures.clicks.check_and_record_left(now, key) {
                    let chest = self.world.get_or_create_chest(pos);
                    if self.player.inventory.held_item.is_none() {
                        if let Some((slot, held)) =
                            chest_slot_and_held_mut(chest, &mut self.player.inventory, key)
                        {
                            *held = slot.take();
                            container_dirty = true;
                        }
                    }
                    if gather_chest_into_cursor(chest, &mut self.player.inventory) {
                        container_dirty = true;
                    }
                    self.audio
                        .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                    handled_left_gesture = true;
                } else if let Some(held) = self.player.inventory.held_item {
                    let chest = self.world.get_or_create_chest(pos);
                    let cur = chest_slot_and_held_mut(chest, &mut self.player.inventory, key)
                        .and_then(|(s, _)| *s);
                    if self.container_gestures.drag.begin_left_split(held, key, cur) {
                        handled_left_gesture = true;
                    }
                }
            }
        }

        let click_left = (!handled_left_gesture && mouse_left_just) || gp_left_just;
        if synced && click_left {
            if let Some(target) = hovered_target {
                let chest = self.world.get_or_create_chest(pos);
                Self::apply_chest_primary_click(
                    target,
                    chest,
                    &mut self.player.inventory,
                    true,
                    false,
                    shift_held,
                );
                container_dirty = true;
                self.audio
                    .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            } else if !close_clicked
                && self.player.inventory.held_item.is_some()
                && mouse_pos
                    .is_some_and(|(mx, my)| !layout.panel_rect().contains_point(mx as i32, my as i32))
            {
                self.drop_held_cursor_item(true, false);
            }
        } else if synced
            && click_right
            && hovered_target.is_none()
            && !close_clicked
            && self.player.inventory.held_item.is_some()
            && mouse_pos
                .is_some_and(|(mx, my)| !layout.panel_rect().contains_point(mx as i32, my as i32))
        {
            self.drop_held_cursor_item(false, false);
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
        self.container_gestures.tick(dt);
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
        let mouse_left_just = left_down && !self.prev_left_down;
        let gp_left_just = input.gp_south_just_pressed || quick_move;
        let is_right_active = right_down || input.gp_btn_west;
        let click_right = (!self.prev_right_down && right_down) || input.gp_west_just_pressed;

        let dim = self.world.active_dimension.to_u8();
        let synced = self.waiting_initial_container_sync != Some((dim, pos));
        let mut container_dirty = false;
        let mut furnace_smelted: Option<(BlockId, u8)> = None;
        let mut pending_cursor_drop_all: Option<bool> = None;

        if synced {
            if self.controls.is_just_pressed(Action::DropItem) {
                if self.player.inventory.held_item.is_some() {
                    pending_cursor_drop_all = Some(input.key_ctrl);
                } else if let Some(target) = hovered_target {
                    let furnace = self.world.get_or_create_furnace(pos);
                    if target == FurnaceSlotTarget::Output {
                        if let Some(st) = &mut furnace.output {
                            let take_count = if input.key_ctrl { st.count } else { 1 };
                            self.player.inventory.held_item = Some(ItemStack::with_meta(
                                st.block,
                                take_count,
                                st.durability,
                                st.meta_id,
                            ));
                            furnace_smelted = Some((st.block, take_count));
                            if st.count > take_count {
                                st.count -= take_count;
                            } else {
                                furnace.output = None;
                            }
                            container_dirty = true;
                            pending_cursor_drop_all = Some(true);
                        }
                    } else if let Some(key) = furnace_target_to_key(target) {
                        if let Some((slot, held)) =
                            furnace_slot_and_held_mut(furnace, &mut self.player.inventory, key)
                        {
                            if let Some(st) = slot {
                                let take_count = if input.key_ctrl { st.count } else { 1 };
                                *held = Some(ItemStack::with_meta(
                                    st.block,
                                    take_count,
                                    st.durability,
                                    st.meta_id,
                                ));
                                if st.count > take_count {
                                    st.count -= take_count;
                                } else {
                                    *slot = None;
                                }
                                container_dirty = true;
                                pending_cursor_drop_all = Some(true);
                            }
                        }
                    }
                }
            }

            if (input.key_f && !self.prev_f_down) || input.gp_l3_just_pressed {
                if let Some(target) = hovered_target {
                    let furnace = self.world.get_or_create_furnace(pos);
                    match target {
                        FurnaceSlotTarget::Input => {
                            std::mem::swap(&mut furnace.input, &mut self.player.inventory.offhand);
                            container_dirty = true;
                        }
                        FurnaceSlotTarget::Fuel => {
                            std::mem::swap(&mut furnace.fuel, &mut self.player.inventory.offhand);
                            container_dirty = true;
                        }
                        FurnaceSlotTarget::Output => {
                            if self.player.inventory.offhand.is_none() {
                                if let Some(out_stack) = furnace.output.take() {
                                    self.player.inventory.offhand = Some(out_stack);
                                    furnace_smelted = Some((out_stack.block, out_stack.count));
                                    container_dirty = true;
                                }
                            }
                        }
                        FurnaceSlotTarget::Main(idx) => {
                            std::mem::swap(
                                &mut self.player.inventory.main[idx],
                                &mut self.player.inventory.offhand,
                            );
                            container_dirty = true;
                        }
                        FurnaceSlotTarget::Hotbar(idx) => {
                            std::mem::swap(
                                &mut self.player.inventory.hotbar[idx],
                                &mut self.player.inventory.offhand,
                            );
                            container_dirty = true;
                        }
                    }
                }
            }

            for i in 0..10 {
                if input.key_digits[i] && !self.prev_key_digits[i] {
                    if let Some(target) = hovered_target {
                        let furnace = self.world.get_or_create_furnace(pos);
                        match target {
                            FurnaceSlotTarget::Input => {
                                std::mem::swap(
                                    &mut furnace.input,
                                    &mut self.player.inventory.hotbar[i],
                                );
                                container_dirty = true;
                            }
                            FurnaceSlotTarget::Fuel => {
                                std::mem::swap(
                                    &mut furnace.fuel,
                                    &mut self.player.inventory.hotbar[i],
                                );
                                container_dirty = true;
                            }
                            FurnaceSlotTarget::Output => {
                                if let Some(out_stack) = furnace.output {
                                    let can_fit = match &mut self.player.inventory.hotbar[i] {
                                        None => {
                                            self.player.inventory.hotbar[i] = Some(out_stack);
                                            true
                                        }
                                        Some(existing)
                                            if existing.block == out_stack.block
                                                && existing.meta_id == out_stack.meta_id
                                                && out_stack.block.max_durability() == 0
                                                && existing.count + out_stack.count <= 64 =>
                                        {
                                            existing.count += out_stack.count;
                                            true
                                        }
                                        _ => false,
                                    };
                                    if can_fit {
                                        furnace.output = None;
                                        furnace_smelted = Some((out_stack.block, out_stack.count));
                                        container_dirty = true;
                                    }
                                }
                            }
                            FurnaceSlotTarget::Main(idx) => {
                                std::mem::swap(
                                    &mut self.player.inventory.main[idx],
                                    &mut self.player.inventory.hotbar[i],
                                );
                                container_dirty = true;
                            }
                            FurnaceSlotTarget::Hotbar(idx) => {
                                self.player.inventory.hotbar.swap(i, idx);
                                container_dirty = true;
                            }
                        }
                    }
                }
            }
        }

        if container_dirty {
            self.container_dirty = true;
            self.send_container_sync_if_mp(2, pos);
            container_dirty = false;
        }
        if let Some(drop_all) = pending_cursor_drop_all {
            self.drop_held_cursor_item(drop_all, false);
        }

        // Creative ŚPM: klonowanie i dragowanie pełnych stosów.
        if !input.mouse_middle && self.container_gestures.drag.kind() == Some(DragKind::MiddleClone)
        {
            self.container_gestures.drag.clear();
        }
        if synced && self.player.gamemode == GameMode::Creative && input.mouse_middle {
            let middle_just = !self.prev_middle_down;
            if let Some(target) = hovered_target {
                let furnace = self.world.get_or_create_furnace(pos);
                if middle_just && self.player.inventory.held_item.is_none() {
                    let cloned = if target == FurnaceSlotTarget::Output {
                        furnace.output.map(Inventory::clone_full_stack)
                    } else {
                        furnace_target_to_key(target).and_then(|key| {
                            furnace_slot_and_held_mut(furnace, &mut self.player.inventory, key)
                                .and_then(|(s, _)| *s)
                                .map(Inventory::clone_full_stack)
                        })
                    };
                    if let Some(st) = cloned {
                        self.player.inventory.held_item = Some(st);
                        container_dirty = true;
                        self.audio
                            .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                    }
                } else if let Some(held_tpl) = self.player.inventory.held_item {
                    if let Some(key) = furnace_target_to_key(target) {
                        if let Some((slot, _)) =
                            furnace_slot_and_held_mut(furnace, &mut self.player.inventory, key)
                        {
                            if self.container_gestures.drag.step_middle_clone(key, slot, held_tpl) {
                                container_dirty = true;
                            }
                        }
                    }
                }
            }
        }

        // PPM / PPM-drag.
        if !is_right_active && self.container_gestures.drag.kind() == Some(DragKind::RightSingle) {
            self.container_gestures.drag.clear();
        }
        if synced && is_right_active {
            if let Some(key) = hovered_target.and_then(furnace_target_to_key) {
                let furnace = self.world.get_or_create_furnace(pos);
                if let Some((slot, held)) =
                    furnace_slot_and_held_mut(furnace, &mut self.player.inventory, key)
                {
                    if click_right {
                        if held.is_none() {
                            Inventory::handle_slot_right_click(slot, held);
                            container_dirty = true;
                            self.audio
                                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                        } else if self.container_gestures.drag.step_right_single(key, slot, held) {
                            container_dirty = true;
                            self.audio
                                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                        }
                    } else if self.container_gestures.drag.kind() == Some(DragKind::RightSingle)
                        && self.container_gestures.drag.step_right_single(key, slot, held)
                    {
                        container_dirty = true;
                    }
                }
            }
        }

        // LPM-drag (`LeftSplit`) + Double-click gather + Shift+2×LPM.
        if synced && !left_down && self.container_gestures.drag.kind() == Some(DragKind::LeftSplit)
        {
            if let Some(single_key) = self.container_gestures.drag.finish_left_split() {
                if let Some(target) = furnace_key_to_target(single_key) {
                    let furnace = self.world.get_or_create_furnace(pos);
                    if let Some(s) = Self::apply_furnace_primary_click(
                        target,
                        furnace,
                        &mut self.player.inventory,
                        true,
                        false,
                        false,
                    ) {
                        furnace_smelted = Some(s);
                    }
                    container_dirty = true;
                    self.audio
                        .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                }
            }
        } else if synced
            && left_down
            && self.container_gestures.drag.kind() == Some(DragKind::LeftSplit)
        {
            if let Some(key) = hovered_target.and_then(furnace_target_to_key) {
                let mut held = self.player.inventory.held_item;
                let mut ctx = FurnaceDragCtx {
                    furnace: self.world.get_or_create_furnace(pos),
                    inv: &mut self.player.inventory,
                };
                if self.container_gestures.drag.step_left_split(
                    key,
                    &mut held,
                    &mut ctx,
                    furnace_slot_mut,
                ) {
                    container_dirty = true;
                    if self.container_gestures.drag.visited_len() > 1 {
                        self.container_gestures.clicks.clear();
                    }
                }
                self.player.inventory.held_item = held;
            }
        }

        let mut handled_left_gesture = false;
        if synced && mouse_left_just {
            if let Some(target) = hovered_target {
                if let Some(key) = furnace_target_to_key(target) {
                    let now = self.container_gestures.clock_secs;
                    if shift_held {
                        if let Some((block, meta_id, region)) =
                            self.container_gestures.clicks.check_shift_double(now, key)
                        {
                            let furnace = self.world.get_or_create_furnace(pos);
                            let moved = match region {
                                0 | 1 => {
                                    let is_hotbar = region == 0;
                                    let len = if is_hotbar { 10 } else { 27 };
                                    let mut moved_any = false;
                                    for idx in 0..len {
                                        let matches = if is_hotbar {
                                            self.player.inventory.hotbar[idx]
                                        } else {
                                            self.player.inventory.main[idx]
                                        }
                                        .is_some_and(|s| s.block == block && s.meta_id == meta_id);
                                        if matches {
                                            moved_any |= shift_move_furnace_player_slot(
                                                is_hotbar,
                                                idx,
                                                &mut self.player.inventory,
                                                furnace,
                                            );
                                        }
                                    }
                                    moved_any
                                }
                                2 => transfer_matching_stacks(
                                    std::slice::from_mut(&mut furnace.input),
                                    &mut self.player.inventory.main,
                                    block,
                                    meta_id,
                                ),
                                3 => transfer_matching_stacks(
                                    std::slice::from_mut(&mut furnace.fuel),
                                    &mut self.player.inventory.main,
                                    block,
                                    meta_id,
                                ),
                                _ => false,
                            };
                            if moved {
                                container_dirty = true;
                            }
                            self.audio
                                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                            handled_left_gesture = true;
                        } else {
                            let furnace = self.world.get_or_create_furnace(pos);
                            let info = match target {
                                FurnaceSlotTarget::Hotbar(i) => {
                                    self.player.inventory.hotbar[i].map(|s| (0u8, s))
                                }
                                FurnaceSlotTarget::Main(i) => {
                                    self.player.inventory.main[i].map(|s| (1u8, s))
                                }
                                FurnaceSlotTarget::Input => furnace.input.map(|s| (2u8, s)),
                                FurnaceSlotTarget::Fuel => furnace.fuel.map(|s| (3u8, s)),
                                FurnaceSlotTarget::Output => None,
                            };
                            if let Some((region, st)) = info {
                                self.container_gestures.clicks.record_shift(
                                    now,
                                    key,
                                    st.block,
                                    st.meta_id,
                                    region,
                                );
                            }
                        }
                    } else if self.container_gestures.clicks.check_and_record_left(now, key) {
                        let furnace = self.world.get_or_create_furnace(pos);
                        if self.player.inventory.held_item.is_none() {
                            if let Some((slot, held)) =
                                furnace_slot_and_held_mut(furnace, &mut self.player.inventory, key)
                            {
                                *held = slot.take();
                                container_dirty = true;
                            }
                        }
                        if gather_furnace_into_cursor(furnace, &mut self.player.inventory) {
                            container_dirty = true;
                        }
                        self.audio
                            .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                        handled_left_gesture = true;
                    } else if let Some(held) = self.player.inventory.held_item {
                        let furnace = self.world.get_or_create_furnace(pos);
                        let cur = furnace_slot_and_held_mut(furnace, &mut self.player.inventory, key)
                            .and_then(|(s, _)| *s);
                        if self.container_gestures.drag.begin_left_split(held, key, cur) {
                            handled_left_gesture = true;
                        }
                    }
                } else {
                    self.container_gestures.clicks.clear();
                }
            }
        }

        let click_left = (!handled_left_gesture && mouse_left_just) || gp_left_just;
        if synced && click_left {
            if let Some(target) = hovered_target {
                let furnace = self.world.get_or_create_furnace(pos);
                if let Some(s) = Self::apply_furnace_primary_click(
                    target,
                    furnace,
                    &mut self.player.inventory,
                    true,
                    false,
                    shift_held,
                ) {
                    furnace_smelted = Some(s);
                }
                container_dirty = true;
                self.audio
                    .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            } else if !close_clicked
                && self.player.inventory.held_item.is_some()
                && mouse_pos
                    .is_some_and(|(mx, my)| !layout.panel_rect().contains_point(mx as i32, my as i32))
            {
                self.drop_held_cursor_item(true, false);
            }
        } else if synced
            && click_right
            && hovered_target.is_none()
            && !close_clicked
            && self.player.inventory.held_item.is_some()
            && mouse_pos
                .is_some_and(|(mx, my)| !layout.panel_rect().contains_point(mx as i32, my as i32))
        {
            self.drop_held_cursor_item(false, false);
        }

        if let Some((block, count)) = furnace_smelted {
            let q_smelt = self.quests.record_smelted(block, count);
            self.process_quest_completions(q_smelt);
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
        self.container_gestures.reset();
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
                let mut left =
                    ItemStack::with_meta(held.block, rem, held.durability, held.meta_id);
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
        self.container_gestures.reset();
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
