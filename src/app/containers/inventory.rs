//! Interakcja z ekranem ekwipunku (crafting 2×2/3×3, książka przepisów, zakładki Creative, zbroja i hotbar).

use crate::core::controls::Action;
use crate::features::blocks::{ArmorSlot, BlockId};
use crate::features::player::{DragKind, GameMode, Inventory, ItemStack, RecipeBook};
use crate::features::ui::{InventoryLayout, InventorySlotTarget};

use super::gestures::{
    gather_inventory_into_cursor, insert_stack_into_slice, inventory_slot_and_held_mut,
    inventory_slot_mut, is_draggable_inventory_key, transfer_matching_stacks, ContainerSlotKey,
};
use crate::app::{AppOutput, GameState, InputState, RustCraftApp};

fn slot_key_to_target(key: ContainerSlotKey) -> Option<InventorySlotTarget> {
    match key {
        ContainerSlotKey::Hotbar(i) => Some(InventorySlotTarget::Hotbar(i)),
        ContainerSlotKey::Main(i) => Some(InventorySlotTarget::Main(i)),
        ContainerSlotKey::Crafting2x2(i) => Some(InventorySlotTarget::Crafting2x2(i)),
        ContainerSlotKey::Crafting3x3(i) => Some(InventorySlotTarget::Crafting3x3(i)),
        ContainerSlotKey::Armor(i) => Some(InventorySlotTarget::Armor(i)),
        ContainerSlotKey::Offhand => Some(InventorySlotTarget::Offhand),
        ContainerSlotKey::Chest(_) | ContainerSlotKey::FurnaceInput | ContainerSlotKey::FurnaceFuel => None,
    }
}

fn target_to_slot_key(target: InventorySlotTarget) -> Option<ContainerSlotKey> {
    match target {
        InventorySlotTarget::Hotbar(i) => Some(ContainerSlotKey::Hotbar(i)),
        InventorySlotTarget::Main(i) => Some(ContainerSlotKey::Main(i)),
        InventorySlotTarget::Crafting2x2(i) => Some(ContainerSlotKey::Crafting2x2(i)),
        InventorySlotTarget::Crafting3x3(i) => Some(ContainerSlotKey::Crafting3x3(i)),
        InventorySlotTarget::Armor(i) => Some(ContainerSlotKey::Armor(i)),
        InventorySlotTarget::Offhand => Some(ContainerSlotKey::Offhand),
        _ => None,
    }
}

/// Resolves a single-frame hotbar scroll step (`-1` = previous/left, `+1` = next/right, `0` = none).
///
/// DLACZEGO: Gdy `scroll_delta != 0.0`, pomijamy `Action::HotbarPrev`/`HotbarNext`, bo starsze pliki
/// `controls.json` mapują `WheelUp`/`WheelDown` odwrotnie niż `invert_scroll` i w tej samej klatce
/// kasowałyby przesunięcie slotu (`-1 + 1 == 0`).
pub(crate) fn resolve_hotbar_scroll_step(
    scroll_delta: f32,
    invert_scroll: bool,
    prev_action: bool,
    next_action: bool,
) -> i8 {
    if scroll_delta != 0.0 {
        let scroll = if invert_scroll { -scroll_delta } else { scroll_delta };
        if scroll > 0.0 {
            -1
        } else if scroll < 0.0 {
            1
        } else {
            0
        }
    } else if prev_action && !next_action {
        -1
    } else if next_action && !prev_action {
        1
    } else {
        0
    }
}

impl RustCraftApp {
    pub(super) fn cycle_hotbar_scroll(&mut self, input: &InputState) {
        let step = resolve_hotbar_scroll_step(
            input.scroll_delta,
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
    }

    pub(super) fn is_close_container_pressed(&self, input: &InputState) -> bool {
        self.controls.is_just_pressed(Action::Inventory)
            || self.controls.is_just_pressed(Action::Pause)
            || (input.key_escape && !self.prev_escape_down)
            || input.gp_east_just_pressed
    }

    pub(crate) fn update_and_render_inventory(
        &mut self,
        dt: f32,
        input: &InputState,
        _mouse_moved: bool,
        out: &mut AppOutput,
    ) {
        let mouse_pos = input.mouse_pos;
        let left_down = input.mouse_left;
        let right_down = input.mouse_right;

        self.container_gestures.tick(dt);
        let in_creative_catalog = self.player.gamemode == GameMode::Creative
            && self.player.creative_tab < crate::ui::CREATIVE_TABS.len() - 1;

        if in_creative_catalog && self.creative_search_focused {
            let text_edit = crate::app::text_input::TextEditInput::from_app(self, input);
            if crate::app::text_input::apply_standard_text_edit(
                &mut self.creative_search,
                &mut self.creative_search_selected,
                24,
                |_| true,
                &text_edit,
            ) {
                self.player.creative_scroll = 0;
            }
        }

        if self.player.gamemode == GameMode::Creative
            && !(in_creative_catalog && self.creative_search_focused)
        {
            let tab_len = crate::ui::CREATIVE_TABS.len();
            if input.gp_lb_just_pressed {
                self.player.creative_tab = (self.player.creative_tab + tab_len - 1) % tab_len;
                self.player.creative_scroll = 0;
                self.audio
                    .play_sound(crate::audio::SoundId::UiClick, 0.6, 1.15);
            } else if input.gp_rb_just_pressed {
                self.player.creative_tab = (self.player.creative_tab + 1) % tab_len;
                self.player.creative_scroll = 0;
                self.audio
                    .play_sound(crate::audio::SoundId::UiClick, 0.6, 1.15);
            }
        }

        let inv_scroll = if self.settings.invert_scroll {
            -input.scroll_delta
        } else {
            input.scroll_delta
        };
        let visible_recipe_indices = self.visible_recipe_book_indices();
        if self.player.gamemode != GameMode::Creative && self.recipe_book_open && inv_scroll != 0.0
        {
            let max_scroll = visible_recipe_indices.len().saturating_sub(5);
            if inv_scroll < 0.0 {
                self.recipe_book_scroll = (self.recipe_book_scroll + 1).min(max_scroll);
            } else {
                self.recipe_book_scroll = self.recipe_book_scroll.saturating_sub(1);
            }
        } else if in_creative_catalog {
            let blocks = crate::ui::filter_creative_blocks(
                self.player.creative_tab,
                &self.creative_search,
            );
            let total_rows = (blocks.len() + 8) / 9;
            let max_scroll = total_rows.saturating_sub(4);
            if inv_scroll < 0.0 {
                self.player.creative_scroll = (self.player.creative_scroll + 1).min(max_scroll);
            } else if inv_scroll > 0.0 {
                self.player.creative_scroll = self.player.creative_scroll.saturating_sub(1);
            }
        } else {
            self.cycle_hotbar_scroll(input);
        }

        let should_close = if in_creative_catalog && self.creative_search_focused {
            (input.key_escape && !self.prev_escape_down) || input.gp_east_just_pressed
        } else {
            self.is_close_container_pressed(input)
        };
        if should_close {
            self.container_gestures.reset();
            let overflow = self.player.inventory.return_crafting_items();
            if self.player.gamemode == GameMode::Creative {
                self.player.inventory.held_item = None;
                self.send_session_inventory_layout();
            } else if let Some(&first) = overflow.first() {
                self.player.inventory.held_item = Some(first);
                self.drop_held_cursor_item(true, true);
                let forward = self.camera.forward().normalized();
                let drop_pos = self.camera.position + forward * 0.5;
                let drop_vel = forward * 5.0;
                let active_dim = self.world.active_dimension.to_u8();
                for extra in overflow.into_iter().skip(1) {
                    self.send_session_drop_item(
                        active_dim,
                        drop_pos,
                        drop_vel,
                        extra.block.to_u8(),
                        extra.count,
                    );
                }
            } else {
                self.send_session_inventory_layout();
            }
            self.creative_search_focused = false;
            self.crafting_table_open = false;
            self.recipe_book_open = false;
            self.recipe_book_status = None;
            self.recipe_book_ghost = None;
            self.state = GameState::Playing;
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            out.request_capture_mouse = true;
            crate::log_info!("MENU", "Closed inventory screen, returning to Playing");
            self.render_menu_world_backdrop();
            return;
        }

        let layout = InventoryLayout::new(
            self.renderer.width,
            self.renderer.height,
            self.crafting_table_open,
        );
        let mut inv_hovered_target = mouse_pos.and_then(|(mx, my)| {
            layout.find_slot_at_with_search(mx as i32, my as i32, &self.player, &self.creative_search)
        });
        if self.player.gamemode != GameMode::Creative {
            if let Some((mx, my)) = mouse_pos {
                if let Some(target) = layout.find_recipe_book_target_at(
                    mx as i32,
                    my as i32,
                    self.recipe_book_open,
                    &visible_recipe_indices,
                    self.recipe_book_scroll,
                ) {
                    inv_hovered_target = Some(target);
                } else if self.recipe_book_open
                    && layout.recipe_book_panel_rect().contains_point(mx as i32, my as i32)
                {
                    inv_hovered_target = None;
                }
            }
        }

        if !(in_creative_catalog && self.creative_search_focused) {
            if self.controls.is_just_pressed(Action::DropItem) {
                if self.player.inventory.held_item.is_some() {
                    self.drop_held_cursor_item(input.key_ctrl, true);
                } else if let Some(target) = inv_hovered_target {
                    if target == InventorySlotTarget::CraftingOutput {
                        self.craft_output_and_drop();
                    } else if let Some(key) = target_to_slot_key(target) {
                        if let Some(slot) = inventory_slot_mut(&mut self.player.inventory, key) {
                            if let Some(st) = slot {
                                let take_count = if input.key_ctrl { st.count } else { 1 };
                                let taken = ItemStack::with_meta(
                                    st.block,
                                    take_count,
                                    st.durability,
                                    st.meta_id,
                                );
                                if st.count > take_count {
                                    st.count -= take_count;
                                } else {
                                    *slot = None;
                                }
                                if matches!(target, InventorySlotTarget::Armor(_)) {
                                    self.audio.play_sound(
                                        crate::audio::SoundId::ArmorEquip,
                                        0.85,
                                        1.0,
                                    );
                                }
                                self.player.inventory.held_item = Some(taken);
                                self.drop_held_cursor_item(true, true);
                            }
                        }
                    }
                }
            }
            if (input.key_f && !self.prev_f_down) || input.gp_l3_just_pressed {
                if let Some(target) = inv_hovered_target {
                    match target {
                        InventorySlotTarget::Hotbar(idx) => {
                            std::mem::swap(
                                &mut self.player.inventory.hotbar[idx],
                                &mut self.player.inventory.offhand,
                            );
                        }
                        InventorySlotTarget::Main(idx) => {
                            std::mem::swap(
                                &mut self.player.inventory.main[idx],
                                &mut self.player.inventory.offhand,
                            );
                        }
                        InventorySlotTarget::Crafting2x2(idx) => {
                            std::mem::swap(
                                &mut self.player.inventory.crafting_2x2[idx],
                                &mut self.player.inventory.offhand,
                            );
                        }
                        InventorySlotTarget::Crafting3x3(idx) => {
                            std::mem::swap(
                                &mut self.player.inventory.crafting_3x3[idx],
                                &mut self.player.inventory.offhand,
                            );
                        }
                        InventorySlotTarget::Armor(armor_idx) => {
                            let expected = ArmorSlot::from_index(armor_idx);
                            if self
                                .player
                                .inventory
                                .offhand
                                .is_none_or(|st| st.block.armor_slot() == Some(expected))
                            {
                                std::mem::swap(
                                    &mut self.player.inventory.armor[armor_idx],
                                    &mut self.player.inventory.offhand,
                                );
                                self.audio.play_sound(
                                    crate::audio::SoundId::ArmorEquip,
                                    0.85,
                                    1.0,
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
            for i in 0..10 {
                if input.key_digits[i] && !self.prev_key_digits[i] {
                    if let Some(target) = inv_hovered_target {
                        match target {
                            InventorySlotTarget::Creative(id) => {
                                self.player.inventory.hotbar[i] =
                                    Some(Inventory::clone_full_stack(ItemStack::new(
                                        BlockId::from_u8(id),
                                        1,
                                    )));
                            }
                            InventorySlotTarget::Hotbar(from_idx) => {
                                self.player.inventory.hotbar.swap(i, from_idx);
                            }
                            InventorySlotTarget::Main(from_idx) => {
                                std::mem::swap(
                                    &mut self.player.inventory.hotbar[i],
                                    &mut self.player.inventory.main[from_idx],
                                );
                            }
                            InventorySlotTarget::Crafting2x2(from_idx) => {
                                std::mem::swap(
                                    &mut self.player.inventory.hotbar[i],
                                    &mut self.player.inventory.crafting_2x2[from_idx],
                                );
                            }
                            InventorySlotTarget::Crafting3x3(from_idx) => {
                                std::mem::swap(
                                    &mut self.player.inventory.hotbar[i],
                                    &mut self.player.inventory.crafting_3x3[from_idx],
                                );
                            }
                            InventorySlotTarget::Armor(armor_idx) => {
                                let expected = ArmorSlot::from_index(armor_idx);
                                if self
                                    .player
                                    .inventory
                                    .hotbar[i]
                                    .is_none_or(|st| st.block.armor_slot() == Some(expected))
                                {
                                    std::mem::swap(
                                        &mut self.player.inventory.hotbar[i],
                                        &mut self.player.inventory.armor[armor_idx],
                                    );
                                    self.audio.play_sound(
                                        crate::audio::SoundId::ArmorEquip,
                                        0.85,
                                        1.0,
                                    );
                                }
                            }
                            InventorySlotTarget::Offhand => {
                                std::mem::swap(
                                    &mut self.player.inventory.hotbar[i],
                                    &mut self.player.inventory.offhand,
                                );
                            }
                            InventorySlotTarget::CraftingOutput => {
                                self.craft_output_to_hotbar(i);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        let quick_move_just = input.gp_right_trigger_just_pressed;
        let shift_held = input.key_shift || input.gp_left_trigger > 0.35 || quick_move_just;
        let mouse_left_just = left_down && !self.prev_left_down;
        let gp_left_just = input.gp_south_just_pressed || quick_move_just;
        let is_right_active = right_down || input.gp_btn_west;
        let click_right = (!self.prev_right_down && right_down) || input.gp_west_just_pressed;

        // Creative ŚPM: klonowanie pełnego stacka i przeciąganie po pustych slotach.
        if !input.mouse_middle && self.container_gestures.drag.kind() == Some(DragKind::MiddleClone)
        {
            self.container_gestures.drag.clear();
        }
        if self.player.gamemode == GameMode::Creative && input.mouse_middle {
            let middle_just = !self.prev_middle_down;
            if let Some(target) = inv_hovered_target {
                if middle_just && self.player.inventory.held_item.is_none() {
                    let cloned = match target {
                        InventorySlotTarget::Creative(id) => Some(Inventory::clone_full_stack(
                            ItemStack::new(BlockId::from_u8(id), 1),
                        )),
                        InventorySlotTarget::CraftingOutput => self
                            .match_active_crafting_grid()
                            .2
                            .map(Inventory::clone_full_stack),
                        _ => target_to_slot_key(target).and_then(|key| {
                            inventory_slot_mut(&mut self.player.inventory, key)
                                .and_then(|slot| *slot)
                                .map(Inventory::clone_full_stack)
                        }),
                    };
                    if let Some(st) = cloned {
                        self.player.inventory.held_item = Some(st);
                        self.audio
                            .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                    }
                } else if let Some(held) = self.player.inventory.held_item {
                    if let Some(key) = target_to_slot_key(target).filter(|&k| is_draggable_inventory_key(k)) {
                        if let Some(slot) = inventory_slot_mut(&mut self.player.inventory, key) {
                            let _ = self.container_gestures.drag.step_middle_clone(key, slot, held);
                        }
                    }
                }
            }
        }

        if !is_right_active && self.container_gestures.drag.kind() == Some(DragKind::RightSingle) {
            self.container_gestures.drag.clear();
        }
        if is_right_active {
            if let Some(target) = inv_hovered_target {
                if matches!(target, InventorySlotTarget::Armor(_)) && click_right {
                    if let InventorySlotTarget::Armor(armor_idx) = target {
                        let slot = &mut self.player.inventory.armor[armor_idx];
                        if self.player.inventory.held_item.is_none() && slot.is_some() {
                            self.player.inventory.held_item = slot.take();
                            self.audio
                                .play_sound(crate::audio::SoundId::ArmorEquip, 0.85, 1.0);
                        }
                    }
                } else if let Some(key) =
                    target_to_slot_key(target).filter(|&k| is_draggable_inventory_key(k))
                {
                    if let Some((slot, held)) =
                        inventory_slot_and_held_mut(&mut self.player.inventory, key)
                    {
                        if click_right && held.is_none() {
                            Inventory::handle_slot_right_click(slot, held);
                        } else {
                            let _ = self.container_gestures.drag.step_right_single(key, slot, held);
                        }
                    }
                }
            }
        }

        // LPM-drag (równy podział stacka na przeciągniętych slotach) + Double-click + Shift+2×LPM.
        if !left_down && self.container_gestures.drag.kind() == Some(DragKind::LeftSplit) {
            if let Some(single_key) = self.container_gestures.drag.finish_left_split() {
                if let Some(target) = slot_key_to_target(single_key) {
                    self.audio
                        .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                    self.handle_inventory_primary_click(target, true, false);
                }
            }
        } else if left_down && self.container_gestures.drag.kind() == Some(DragKind::LeftSplit) {
            if let Some(key) = inv_hovered_target
                .and_then(target_to_slot_key)
                .filter(|&k| is_draggable_inventory_key(k))
            {
                let mut held = self.player.inventory.held_item;
                if self.container_gestures.drag.step_left_split(
                    key,
                    &mut held,
                    &mut self.player.inventory,
                    inventory_slot_mut,
                ) && self.container_gestures.drag.visited_len() > 1
                {
                    self.container_gestures.clicks.clear();
                }
                self.player.inventory.held_item = held;
            }
        }

        let mut handled_left_gesture = false;
        if mouse_left_just {
            if let Some(target) = inv_hovered_target {
                if let Some(key) = target_to_slot_key(target).filter(|&k| is_draggable_inventory_key(k))
                {
                    let now = self.container_gestures.clock_secs;
                    if shift_held {
                        if let Some((block, meta_id, region)) =
                            self.container_gestures.clicks.check_shift_double(now, key)
                        {
                            self.audio
                                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                            match region {
                                0 => {
                                    let _ = transfer_matching_stacks(
                                        &mut self.player.inventory.hotbar,
                                        &mut self.player.inventory.main,
                                        block,
                                        meta_id,
                                    );
                                }
                                1 => {
                                    let _ = transfer_matching_stacks(
                                        &mut self.player.inventory.main,
                                        &mut self.player.inventory.hotbar,
                                        block,
                                        meta_id,
                                    );
                                }
                                _ => {}
                            }
                            handled_left_gesture = true;
                        } else if let Some((region, st)) = match key {
                            ContainerSlotKey::Hotbar(idx) => {
                                self.player.inventory.hotbar[idx].map(|s| (0u8, s))
                            }
                            ContainerSlotKey::Main(idx) => {
                                self.player.inventory.main[idx].map(|s| (1u8, s))
                            }
                            _ => None,
                        } {
                            self.container_gestures.clicks.record_shift(
                                now,
                                key,
                                st.block,
                                st.meta_id,
                                region,
                            );
                        }
                    } else if self.container_gestures.clicks.check_and_record_left(now, key) {
                        self.audio
                            .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                        if self.player.inventory.held_item.is_none() {
                            if let Some(slot) = inventory_slot_mut(&mut self.player.inventory, key) {
                                self.player.inventory.held_item = slot.take();
                            }
                        }
                        let _ = gather_inventory_into_cursor(
                            &mut self.player.inventory,
                            self.crafting_table_open,
                        );
                        handled_left_gesture = true;
                    } else if let Some(held) = self.player.inventory.held_item {
                        let current_slot = inventory_slot_mut(&mut self.player.inventory, key)
                            .and_then(|s| *s);
                        if self.container_gestures.drag.begin_left_split(held, key, current_slot) {
                            handled_left_gesture = true;
                        }
                    }
                } else {
                    self.container_gestures.clicks.clear();
                }
            }
        }

        let click_left = (!handled_left_gesture && mouse_left_just) || gp_left_just;
        if click_left
            || (click_right
                && inv_hovered_target.is_some_and(|t| {
                    matches!(
                        t,
                        InventorySlotTarget::CreativeTab(_)
                            | InventorySlotTarget::CreativeScrollUp
                            | InventorySlotTarget::CreativeScrollDown
                            | InventorySlotTarget::Creative(_)
                            | InventorySlotTarget::Trash
                            | InventorySlotTarget::CraftingOutput
                    )
                }))
        {
            if let Some(target) = inv_hovered_target {
                self.audio
                    .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                self.handle_inventory_primary_click(target, click_left, shift_held);
            } else if click_left {
                self.creative_search_focused = false;
                self.creative_search_selected = false;
                if self.player.inventory.held_item.is_some()
                    && mouse_pos.is_some_and(|(mx, my)| {
                        !layout.is_point_inside_ui(mx as i32, my as i32, &self.player)
                    })
                {
                    self.drop_held_cursor_item(true, true);
                }
            }
        } else if click_right
            && inv_hovered_target.is_none()
            && self.player.inventory.held_item.is_some()
            && mouse_pos.is_some_and(|(mx, my)| {
                !layout.is_point_inside_ui(mx as i32, my as i32, &self.player)
            })
        {
            self.drop_held_cursor_item(false, true);
        }

        self.render_menu_world_backdrop();
        self.renderer.draw_inventory_with_meta(
            &self.player,
            inv_hovered_target,
            self.crafting_table_open,
            &self.recipe_book,
            &visible_recipe_indices,
            self.recipe_book_open,
            self.recipe_book_scroll,
            self.recipe_book_status,
            self.recipe_book_filter_craftable,
            self.recipe_book_ghost,
            &self.creative_search,
            self.creative_search_focused,
            mouse_pos,
            self.is_gamepad_active,
            &self.item_metas,
            self.local_skin.as_ref(),
            self.settings.skin_slim,
        );
    }

    fn handle_inventory_primary_click(
        &mut self,
        target: InventorySlotTarget,
        click_left: bool,
        shift_held: bool,
    ) {
        if !matches!(
            target,
            InventorySlotTarget::CreativeSearchBox | InventorySlotTarget::CreativeSearchClear
        ) {
            self.creative_search_focused = false;
            self.creative_search_selected = false;
        }
        if matches!(
            target,
            InventorySlotTarget::Crafting2x2(_)
                | InventorySlotTarget::Crafting3x3(_)
                | InventorySlotTarget::CraftingOutput
        ) {
            self.recipe_book_ghost = None;
        }
        match target {
            InventorySlotTarget::CreativeSearchBox => {
                self.creative_search_focused = true;
            }
            InventorySlotTarget::CreativeSearchClear => {
                self.creative_search.clear();
                self.creative_search_selected = false;
                self.player.creative_scroll = 0;
                self.creative_search_focused = true;
            }
            InventorySlotTarget::CreativeTab(tab_idx) => {
                self.player.creative_tab = tab_idx;
                self.player.creative_scroll = 0;
            }
            InventorySlotTarget::CreativeScrollUp => {
                self.player.creative_scroll = self.player.creative_scroll.saturating_sub(1);
            }
            InventorySlotTarget::CreativeScrollDown => {
                let blocks = crate::ui::filter_creative_blocks(
                    self.player.creative_tab,
                    &self.creative_search,
                );
                let total_rows = (blocks.len() + 8) / 9;
                let max_scroll = total_rows.saturating_sub(4);
                self.player.creative_scroll = (self.player.creative_scroll + 1).min(max_scroll);
            }
            InventorySlotTarget::RecipeBookToggle => {
                self.recipe_book_open = !self.recipe_book_open;
                self.recipe_book_status = None;
                self.recipe_book_scroll = 0;
                self.recipe_book_ghost = None;
            }
            InventorySlotTarget::RecipeBookFilterToggle => {
                self.recipe_book_filter_craftable = !self.recipe_book_filter_craftable;
                self.recipe_book_scroll = 0;
                self.recipe_book_status = None;
            }
            InventorySlotTarget::RecipeEntry(recipe_index) => {
                self.load_recipe_into_grid(recipe_index, shift_held);
            }
            InventorySlotTarget::Creative(id) => {
                let block = BlockId::from_u8(id);
                if shift_held {
                    let placed = if let Some(slot) =
                        self.player.inventory.hotbar.iter_mut().find(|s| s.is_none())
                    {
                        *slot = Some(ItemStack::new(block, 64));
                        true
                    } else {
                        false
                    };
                    if !placed {
                        self.player.inventory.hotbar[self.player.selected_hotbar_slot as usize] =
                            Some(ItemStack::new(block, 64));
                    }
                } else {
                    self.player.inventory.held_item = Some(ItemStack::new(block, 64));
                }
            }
            InventorySlotTarget::Trash => {
                if shift_held || !click_left {
                    self.player.inventory.hotbar.fill(None);
                    self.player.inventory.main.fill(None);
                    self.player.inventory.armor.fill(None);
                    self.player.inventory.offhand = None;
                    self.player.inventory.crafting_2x2.fill(None);
                    self.player.inventory.crafting_3x3.fill(None);
                }
                self.player.inventory.held_item = None;
            }
            InventorySlotTarget::Hotbar(idx) => {
                if click_left {
                    if shift_held {
                        if self.player.inventory.try_equip_hotbar_if_empty(idx) {
                            self.audio
                                .play_sound(crate::audio::SoundId::ArmorEquip, 0.85, 1.0);
                        } else if let Some(st) = self.player.inventory.hotbar[idx].take() {
                            let rem = insert_stack_into_slice(&mut self.player.inventory.main, st);
                            if rem > 0 {
                                self.player.inventory.hotbar[idx] =
                                    Some(ItemStack::with_meta(st.block, rem, st.durability, st.meta_id));
                            }
                        }
                    } else {
                        Inventory::handle_slot_left_click(
                            &mut self.player.inventory.hotbar[idx],
                            &mut self.player.inventory.held_item,
                        );
                    }
                }
            }
            InventorySlotTarget::Main(idx) => {
                if click_left {
                    if shift_held {
                        if self.player.inventory.try_equip_main_if_empty(idx) {
                            self.audio
                                .play_sound(crate::audio::SoundId::ArmorEquip, 0.85, 1.0);
                        } else if let Some(st) = self.player.inventory.main[idx].take() {
                            let rem =
                                insert_stack_into_slice(&mut self.player.inventory.hotbar, st);
                            if rem > 0 {
                                self.player.inventory.main[idx] =
                                    Some(ItemStack::with_meta(st.block, rem, st.durability, st.meta_id));
                            }
                        }
                    } else {
                        Inventory::handle_slot_left_click(
                            &mut self.player.inventory.main[idx],
                            &mut self.player.inventory.held_item,
                        );
                    }
                }
            }
            InventorySlotTarget::Crafting2x2(idx) => {
                if click_left {
                    if shift_held {
                        if let Some(st) = self.player.inventory.crafting_2x2[idx].take() {
                            let rem = self.player.inventory.add_stack(st);
                            if rem > 0 {
                                self.player.inventory.crafting_2x2[idx] =
                                    Some(ItemStack::with_meta(st.block, rem, st.durability, st.meta_id));
                            }
                        }
                    } else {
                        Inventory::handle_slot_left_click(
                            &mut self.player.inventory.crafting_2x2[idx],
                            &mut self.player.inventory.held_item,
                        );
                    }
                }
            }
            InventorySlotTarget::Crafting3x3(idx) => {
                if click_left {
                    if shift_held {
                        if let Some(st) = self.player.inventory.crafting_3x3[idx].take() {
                            let rem = self.player.inventory.add_stack(st);
                            if rem > 0 {
                                self.player.inventory.crafting_3x3[idx] =
                                    Some(ItemStack::with_meta(st.block, rem, st.durability, st.meta_id));
                            }
                        }
                    } else {
                        Inventory::handle_slot_left_click(
                            &mut self.player.inventory.crafting_3x3[idx],
                            &mut self.player.inventory.held_item,
                        );
                    }
                }
            }
            InventorySlotTarget::Armor(armor_idx) => {
                let slot = &mut self.player.inventory.armor[armor_idx];
                if shift_held {
                    if let Some(st) = slot.take() {
                        let rem = self.player.inventory.add_stack(st);
                        if rem > 0 {
                            self.player.inventory.armor[armor_idx] =
                                Some(ItemStack::with_meta(st.block, rem, st.durability, st.meta_id));
                        } else {
                            self.audio
                                .play_sound(crate::audio::SoundId::ArmorEquip, 0.85, 1.0);
                        }
                    }
                } else if let Some(held) = self.player.inventory.held_item {
                    let expected_slot = ArmorSlot::from_index(armor_idx);
                    if held.block.armor_slot() == Some(expected_slot) {
                        std::mem::swap(slot, &mut self.player.inventory.held_item);
                        self.audio
                            .play_sound(crate::audio::SoundId::ArmorEquip, 0.85, 1.0);
                    }
                } else if slot.is_some() {
                    self.player.inventory.held_item = slot.take();
                    self.audio
                        .play_sound(crate::audio::SoundId::ArmorEquip, 0.85, 1.0);
                }
            }
            InventorySlotTarget::Offhand => {
                if click_left {
                    if shift_held {
                        if let Some(st) = self.player.inventory.offhand.take() {
                            let rem = self.player.inventory.add_stack(st);
                            if rem > 0 {
                                self.player.inventory.offhand = Some(ItemStack::with_meta(
                                    st.block,
                                    rem,
                                    st.durability,
                                    st.meta_id,
                                ));
                            }
                        }
                    } else {
                        Inventory::handle_slot_left_click(
                            &mut self.player.inventory.offhand,
                            &mut self.player.inventory.held_item,
                        );
                    }
                }
            }
            InventorySlotTarget::CraftingOutput => {
                self.take_crafting_output(shift_held);
            }
        }
    }

    fn visible_recipe_book_indices(&self) -> Vec<usize> {
        let unlocked = self.recipe_book.unlocked_recipe_indices(&self.achievements);
        let grid_dim = if self.crafting_table_open { 3 } else { 2 };
        let grid: &[Option<ItemStack>] = if self.crafting_table_open {
            &self.player.inventory.crafting_3x3
        } else {
            &self.player.inventory.crafting_2x2
        };
        unlocked
            .into_iter()
            .filter(|&idx| {
                let Some(r) = self.recipe_book.recipes().get(idx) else {
                    return false;
                };
                if r.width == 0 || r.height == 0 || r.width > grid_dim || r.height > grid_dim {
                    return false;
                }
                if !self.recipe_book_filter_craftable {
                    return true;
                }
                r.pattern.iter().flatten().all(|&ing| {
                    let req = r.pattern.iter().filter(|s| **s == Some(ing)).count() as u16;
                    let inv_cnt = self.player.inventory.count_item(ing);
                    let grid_cnt: u16 = grid
                        .iter()
                        .flatten()
                        .filter(|s| s.block == ing)
                        .map(|s| s.count as u16)
                        .sum();
                    let held_cnt = self
                        .player
                        .inventory
                        .held_item
                        .filter(|s| s.block == ing)
                        .map_or(0, |s| s.count as u16);
                    inv_cnt + grid_cnt + held_cnt >= req
                })
            })
            .collect()
    }

    fn load_recipe_into_grid(&mut self, recipe_index: usize, fill_max: bool) {
        self.recipe_book_status = None;
        let Some(recipe) = self.recipe_book.recipes().get(recipe_index).cloned() else {
            crate::log_error!(
                "CRAFTING",
                "Recipe book referenced missing recipe {}",
                recipe_index
            );
            self.recipe_book_status = Some("Recipe unavailable");
            return;
        };
        let grid_dim = if self.crafting_table_open { 3 } else { 2 };
        if recipe.width == 0
            || recipe.height == 0
            || recipe.width > grid_dim
            || recipe.height > grid_dim
            || recipe.pattern.len() != recipe.width * recipe.height
        {
            self.recipe_book_status = Some("Recipe does not fit");
            return;
        }

        let mut expected = [None; 9];
        for (index, &ingredient) in recipe.pattern.iter().enumerate() {
            let row = index / recipe.width;
            let col = index % recipe.width;
            expected[row * grid_dim + col] = ingredient;
        }

        let grid_len = grid_dim * grid_dim;
        let active_matches = {
            let grid: &[Option<ItemStack>] = if self.crafting_table_open {
                &self.player.inventory.crafting_3x3
            } else {
                &self.player.inventory.crafting_2x2
            };
            self.player.inventory.held_item.is_none()
                && grid.iter().take(grid_len).enumerate().all(|(i, slot)| match (slot, expected[i]) {
                    (None, _) => true,
                    (Some(st), Some(exp)) => st.block == exp,
                    (Some(_), None) => false,
                })
        };

        if !active_matches {
            // Automatycznie odkładamy poprzednie przedmioty z siatki i kursora do plecaka.
            let mut staged = self.player.inventory.clone();
            let mut to_return = Vec::new();
            let grid_mut = if self.crafting_table_open {
                &mut staged.crafting_3x3[..]
            } else {
                &mut staged.crafting_2x2[..]
            };
            for slot in grid_mut.iter_mut() {
                if let Some(st) = slot.take() {
                    to_return.push(st);
                }
            }
            if let Some(st) = staged.held_item.take() {
                to_return.push(st);
            }
            let mut fits = true;
            for st in to_return {
                let mut rem = insert_stack_into_slice(&mut staged.main, st);
                if rem > 0 {
                    rem = insert_stack_into_slice(
                        &mut staged.hotbar,
                        ItemStack::with_meta(st.block, rem, st.durability, st.meta_id),
                    );
                }
                if rem > 0 {
                    fits = false;
                    break;
                }
            }
            if !fits {
                self.recipe_book_status = Some("Inventory full");
                return;
            }
            self.player.inventory = staged;
        }

        let desired_sets: u16 = if fill_max { 64 } else { 1 };
        let mut avail_sets: u16 = desired_sets;
        for &ingredient in recipe.pattern.iter().flatten() {
            let req = recipe
                .pattern
                .iter()
                .filter(|s| **s == Some(ingredient))
                .count() as u16;
            avail_sets = avail_sets.min(self.player.inventory.count_item(ingredient) / req);
        }

        let slot_space_sets: u16 = {
            let grid: &[Option<ItemStack>] = if self.crafting_table_open {
                &self.player.inventory.crafting_3x3
            } else {
                &self.player.inventory.crafting_2x2
            };
            expected
                .iter()
                .take(grid_len)
                .enumerate()
                .filter_map(|(idx, exp)| exp.map(|b| (grid[idx], b)))
                .map(|(cur, b)| {
                    if b.is_damageable() {
                        u16::from(cur.is_none())
                    } else {
                        cur.map_or(64u16, |s| 64u16.saturating_sub(s.count as u16))
                    }
                })
                .min()
                .unwrap_or(0)
        };

        let load_sets = desired_sets.min(avail_sets).min(slot_space_sets) as u8;
        if load_sets == 0 {
            let grid: &[Option<ItemStack>] = if self.crafting_table_open {
                &self.player.inventory.crafting_3x3
            } else {
                &self.player.inventory.crafting_2x2
            };
            if self
                .recipe_book
                .match_grid(grid, grid_dim, grid_dim)
                .is_none()
            {
                self.recipe_book_ghost = Some(recipe_index);
                self.recipe_book_status = Some("Missing ingredients");
            }
            return;
        }

        for &ingredient in recipe.pattern.iter().flatten() {
            for _ in 0..load_sets {
                let _ = self.player.inventory.consume_item(ingredient);
            }
        }
        let grid_mut = if self.crafting_table_open {
            &mut self.player.inventory.crafting_3x3[..]
        } else {
            &mut self.player.inventory.crafting_2x2[..]
        };
        for (idx, exp) in expected.iter().take(grid_len).enumerate() {
            if let Some(block) = *exp {
                if let Some(existing) = &mut grid_mut[idx] {
                    existing.count += load_sets;
                } else {
                    grid_mut[idx] = Some(ItemStack::new(block, load_sets));
                }
            }
        }
        self.recipe_book_ghost = None;
    }

    fn match_active_crafting_grid(&self) -> (u8, Vec<u8>, Option<ItemStack>) {
        if self.crafting_table_open {
            (
                3u8,
                self.player
                    .inventory
                    .crafting_3x3
                    .iter()
                    .map(|s| s.map_or(0, |st| st.block.to_u8()))
                    .collect(),
                self.recipe_book
                    .match_grid(&self.player.inventory.crafting_3x3, 3, 3),
            )
        } else {
            (
                2u8,
                self.player
                    .inventory
                    .crafting_2x2
                    .iter()
                    .map(|s| s.map_or(0, |st| st.block.to_u8()))
                    .collect(),
                self.recipe_book
                    .match_grid(&self.player.inventory.crafting_2x2, 2, 2),
            )
        }
    }

    fn record_craft_side_effects_and_consume(&mut self, res: ItemStack) {
        let unlocked = self.achievements.record_crafted(res.count);
        self.process_achievement_unlocks(unlocked);
        let q_craft = self.quests.record_crafted(res.block, res.count);
        self.process_quest_completions(q_craft);
        self.record_collected_item(res.block);
        if self.crafting_table_open {
            RecipeBook::consume_grid(&mut self.player.inventory.crafting_3x3);
        } else {
            RecipeBook::consume_grid(&mut self.player.inventory.crafting_2x2);
        }
    }

    fn craft_output_and_drop(&mut self) {
        let (grid_size, pattern, Some(res)) = self.match_active_crafting_grid() else {
            return;
        };
        crate::log_info!("CRAFTING", "Crafted and dropped {}x {:?}", res.count, res.block);
        self.record_craft_side_effects_and_consume(res);
        self.send_session_craft_recipe(grid_size, &pattern, 1, true);
        let prev_held = self.player.inventory.held_item.take();
        self.player.inventory.held_item = Some(res);
        self.drop_held_cursor_item(true, false);
        self.player.inventory.held_item = prev_held;
    }

    fn craft_output_to_hotbar(&mut self, hotbar_idx: usize) {
        if self.player.inventory.held_item.is_some() {
            return;
        }
        let (grid_size, pattern, Some(res)) = self.match_active_crafting_grid() else {
            return;
        };
        let can_fit = match self.player.inventory.hotbar[hotbar_idx] {
            None => true,
            Some(existing) => {
                !res.block.is_damageable()
                    && existing.block == res.block
                    && existing.meta_id == res.meta_id
                    && existing.count as u16 + res.count as u16 <= 64
            }
        };
        if !can_fit {
            return;
        }
        crate::log_info!(
            "CRAFTING",
            "Crafted {}x {:?} into hotbar slot {}",
            res.count,
            res.block,
            hotbar_idx
        );
        self.record_craft_side_effects_and_consume(res);
        if let Some(existing) = &mut self.player.inventory.hotbar[hotbar_idx] {
            existing.count += res.count;
        } else {
            self.player.inventory.hotbar[hotbar_idx] = Some(res);
        }
        self.audio
            .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
        self.send_session_craft_recipe(grid_size, &pattern, 1, true);
        self.send_session_inventory_layout_preserving_grid();
    }

    fn take_crafting_output(&mut self, shift_held: bool) {
        let (grid_size, pattern, result) = self.match_active_crafting_grid();
        let Some(res) = result else { return };
        if shift_held {
            let active_grid = if self.crafting_table_open {
                &self.player.inventory.crafting_3x3[..]
            } else {
                &self.player.inventory.crafting_2x2[..]
            };
            let max_batches = active_grid
                .iter()
                .flatten()
                .map(|st| st.count)
                .min()
                .unwrap_or(0)
                .clamp(0, 64);
            let mut crafted_times = 0u8;
            for _ in 0..max_batches {
                if !self.player.inventory.can_fit_stack(res) {
                    break;
                }
                let rem = self.player.inventory.add_stack(res);
                debug_assert_eq!(rem, 0);
                self.record_craft_side_effects_and_consume(res);
                crafted_times += 1;
            }
            if crafted_times > 0 {
                crate::log_info!(
                    "CRAFTING",
                    "Quick-crafted {}x {:?} ({} batches)",
                    crafted_times as u16 * res.count as u16,
                    res.block,
                    crafted_times
                );
                self.send_session_craft_recipe(grid_size, &pattern, crafted_times, false);
            }
            return;
        }
        let can_take = match self.player.inventory.held_item {
            None => true,
            Some(h) => {
                !res.block.is_damageable()
                    && h.block == res.block
                    && h.meta_id == res.meta_id
                    && h.count + res.count <= 64
            }
        };
        if !can_take {
            return;
        }
        crate::log_info!("CRAFTING", "Crafted {}x {:?}", res.count, res.block);
        self.record_craft_side_effects_and_consume(res);
        if let Some(h) = &mut self.player.inventory.held_item {
            h.count += res.count;
        } else {
            self.player.inventory.held_item = Some(res);
        }
        self.send_session_craft_recipe(grid_size, &pattern, 1, true);
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_hotbar_scroll_step;

    #[test]
    fn test_hotbar_scroll_does_not_cancel_with_legacy_bindings() {
        // Legacy controls.json binds WheelUp -> HotbarNext and WheelDown -> HotbarPrev.
        // With invert_scroll = false, scrolling up (+1.0) must still step -1 (left/prev)
        // even when next_action fires simultaneously in the same frame.
        assert_eq!(resolve_hotbar_scroll_step(1.0, false, false, true), -1);
        assert_eq!(resolve_hotbar_scroll_step(-1.0, false, true, false), 1);

        // With invert_scroll = true, scrolling up (+1.0) steps +1 and down (-1.0) steps -1.
        assert_eq!(resolve_hotbar_scroll_step(1.0, true, true, false), 1);
        assert_eq!(resolve_hotbar_scroll_step(-1.0, true, false, true), -1);

        // Without mouse wheel input, gamepad LB/RB or key bindings still work normally.
        assert_eq!(resolve_hotbar_scroll_step(0.0, false, true, false), -1);
        assert_eq!(resolve_hotbar_scroll_step(0.0, false, false, true), 1);
        assert_eq!(resolve_hotbar_scroll_step(0.0, false, false, false), 0);
    }
}
