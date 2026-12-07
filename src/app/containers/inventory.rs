//! Interakcja z ekranem ekwipunku (crafting 2×2/3×3, książka przepisów, zakładki Creative, zbroja i hotbar).

use crate::core::controls::Action;
use crate::features::blocks::{ArmorSlot, BlockId};
use crate::features::player::{GameMode, Inventory, ItemStack, RecipeBook};
use crate::features::ui::{InventoryLayout, InventorySlotTarget};

use crate::app::{AppOutput, GameState, InputState, RustCraftApp};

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

        let _ = dt;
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
        let unlocked_recipe_indices = self.recipe_book.unlocked_recipe_indices(&self.achievements);
        if self.crafting_table_open
            && self.player.gamemode != GameMode::Creative
            && self.recipe_book_open
            && inv_scroll != 0.0
        {
            let max_scroll = unlocked_recipe_indices.len().saturating_sub(5);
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
            self.player.inventory.return_crafting_items();
            if self.player.gamemode == GameMode::Creative {
                self.player.inventory.held_item = None;
            }
            self.send_session_inventory_layout();
            self.creative_search_focused = false;
            self.crafting_table_open = false;
            self.recipe_book_open = false;
            self.recipe_book_status = None;
            self.state = GameState::Playing;
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            out.request_capture_mouse = true;
            crate::log_info!("MENU", "Closed inventory screen, returning to Playing");
        }

        let layout = InventoryLayout::new(
            self.renderer.width,
            self.renderer.height,
            self.crafting_table_open,
        );
        let mut inv_hovered_target = mouse_pos.and_then(|(mx, my)| {
            layout.find_slot_at_with_search(mx as i32, my as i32, &self.player, &self.creative_search)
        });
        if self.crafting_table_open && self.player.gamemode != GameMode::Creative {
            if let Some((mx, my)) = mouse_pos {
                if let Some(target) = layout.find_recipe_book_target_at(
                    mx as i32,
                    my as i32,
                    self.recipe_book_open,
                    &unlocked_recipe_indices,
                    self.recipe_book_scroll,
                ) {
                    inv_hovered_target = Some(target);
                }
            }
        }

        if !(in_creative_catalog && self.creative_search_focused) {
            if self.controls.is_just_pressed(Action::DropItem) {
                if self.player.inventory.held_item.is_some() {
                    self.drop_held_cursor_item(input.key_ctrl, true);
                } else if let Some(target) = inv_hovered_target {
                    let slot_opt: Option<&mut Option<ItemStack>> = match target {
                        InventorySlotTarget::Hotbar(idx) => {
                            Some(&mut self.player.inventory.hotbar[idx])
                        }
                        InventorySlotTarget::Main(idx) => {
                            Some(&mut self.player.inventory.main[idx])
                        }
                        InventorySlotTarget::Offhand => Some(&mut self.player.inventory.offhand),
                        _ => None,
                    };
                    if let Some(slot) = slot_opt {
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
                            self.player.inventory.held_item = Some(taken);
                            self.drop_held_cursor_item(true, true);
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
                                Some(ItemStack::new(BlockId::from_u8(id), 64));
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
                        InventorySlotTarget::Armor(armor_idx) => {
                            std::mem::swap(
                                &mut self.player.inventory.hotbar[i],
                                &mut self.player.inventory.armor[armor_idx],
                            );
                        }
                        InventorySlotTarget::Offhand => {
                            std::mem::swap(
                                &mut self.player.inventory.hotbar[i],
                                &mut self.player.inventory.offhand,
                            );
                        }
                        _ => {}
                    }
                    }
                }
            }
        }

        let quick_move_just = input.gp_right_trigger_just_pressed;
        let shift_held = input.key_shift || input.gp_left_trigger > 0.35 || quick_move_just;
        let click_left =
            (left_down && !self.prev_left_down) || input.gp_south_just_pressed || quick_move_just;
        let is_right_active = right_down || input.gp_btn_west;
        let click_right = (!self.prev_right_down && right_down) || input.gp_west_just_pressed;

        if !is_right_active {
            self.right_drag_visited.clear();
        }

        if is_right_active {
            if let Some(target) = inv_hovered_target {
                if matches!(
                    target,
                    InventorySlotTarget::Hotbar(_)
                        | InventorySlotTarget::Main(_)
                        | InventorySlotTarget::Crafting2x2(_)
                        | InventorySlotTarget::Crafting3x3(_)
                        | InventorySlotTarget::Armor(_)
                        | InventorySlotTarget::Offhand
                ) && !self.right_drag_visited.contains(&target)
                {
                    self.right_drag_visited.push(target);
                    match target {
                        InventorySlotTarget::Hotbar(idx) => {
                            if click_right && self.player.inventory.held_item.is_none() {
                                if self.player.inventory.try_auto_equip_hotbar(idx) {
                                    self.audio.play_sound(
                                        crate::audio::SoundId::ArmorEquip,
                                        0.85,
                                        1.0,
                                    );
                                } else {
                                    let slot = &mut self.player.inventory.hotbar[idx];
                                    Inventory::handle_slot_right_click(
                                        slot,
                                        &mut self.player.inventory.held_item,
                                    );
                                }
                            } else {
                                let slot = &mut self.player.inventory.hotbar[idx];
                                Inventory::handle_slot_right_drag(
                                    slot,
                                    &mut self.player.inventory.held_item,
                                );
                            }
                        }
                        InventorySlotTarget::Main(idx) => {
                            if click_right && self.player.inventory.held_item.is_none() {
                                if self.player.inventory.try_auto_equip_main(idx) {
                                    self.audio.play_sound(
                                        crate::audio::SoundId::ArmorEquip,
                                        0.85,
                                        1.0,
                                    );
                                } else {
                                    let slot = &mut self.player.inventory.main[idx];
                                    Inventory::handle_slot_right_click(
                                        slot,
                                        &mut self.player.inventory.held_item,
                                    );
                                }
                            } else {
                                let slot = &mut self.player.inventory.main[idx];
                                Inventory::handle_slot_right_drag(
                                    slot,
                                    &mut self.player.inventory.held_item,
                                );
                            }
                        }
                        InventorySlotTarget::Crafting2x2(idx) => {
                            let slot = &mut self.player.inventory.crafting_2x2[idx];
                            if click_right && self.player.inventory.held_item.is_none() {
                                Inventory::handle_slot_right_click(
                                    slot,
                                    &mut self.player.inventory.held_item,
                                );
                            } else {
                                Inventory::handle_slot_right_drag(
                                    slot,
                                    &mut self.player.inventory.held_item,
                                );
                            }
                        }
                        InventorySlotTarget::Crafting3x3(idx) => {
                            let slot = &mut self.player.inventory.crafting_3x3[idx];
                            if click_right && self.player.inventory.held_item.is_none() {
                                Inventory::handle_slot_right_click(
                                    slot,
                                    &mut self.player.inventory.held_item,
                                );
                            } else {
                                Inventory::handle_slot_right_drag(
                                    slot,
                                    &mut self.player.inventory.held_item,
                                );
                            }
                        }
                        InventorySlotTarget::Armor(armor_idx) => {
                            let slot = &mut self.player.inventory.armor[armor_idx];
                            if click_right
                                && self.player.inventory.held_item.is_none()
                                && slot.is_some()
                            {
                                self.player.inventory.held_item = slot.take();
                                self.audio.play_sound(
                                    crate::audio::SoundId::ArmorEquip,
                                    0.85,
                                    1.0,
                                );
                            }
                        }
                        InventorySlotTarget::Offhand => {
                            let slot = &mut self.player.inventory.offhand;
                            if click_right && self.player.inventory.held_item.is_none() {
                                Inventory::handle_slot_right_click(
                                    slot,
                                    &mut self.player.inventory.held_item,
                                );
                            } else {
                                Inventory::handle_slot_right_drag(
                                    slot,
                                    &mut self.player.inventory.held_item,
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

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
            &unlocked_recipe_indices,
            self.recipe_book_open,
            self.recipe_book_scroll,
            self.recipe_book_status,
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
                self.audio
                    .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            }
            InventorySlotTarget::RecipeEntry(recipe_index) => {
                self.load_recipe_into_3x3(recipe_index);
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
                }
                self.player.inventory.held_item = None;
            }
            InventorySlotTarget::Hotbar(idx) => {
                if click_left {
                    if shift_held {
                        if self.player.inventory.try_auto_equip_hotbar(idx) {
                            self.audio
                                .play_sound(crate::audio::SoundId::ArmorEquip, 0.85, 1.0);
                        } else if let Some(st) = self.player.inventory.hotbar[idx].take() {
                            let rem = Self::transfer_to_slots(&mut self.player.inventory.main, st);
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
                        if self.player.inventory.try_auto_equip_main(idx) {
                            self.audio
                                .play_sound(crate::audio::SoundId::ArmorEquip, 0.85, 1.0);
                        } else if let Some(st) = self.player.inventory.main[idx].take() {
                            let rem =
                                Self::transfer_to_slots(&mut self.player.inventory.hotbar, st);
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
                            let rem = Self::transfer_to_slots(&mut self.player.inventory.main, st);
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
                            let rem = Self::transfer_to_slots(&mut self.player.inventory.main, st);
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
                    Inventory::handle_slot_left_click(
                        &mut self.player.inventory.offhand,
                        &mut self.player.inventory.held_item,
                    );
                }
            }
            InventorySlotTarget::CraftingOutput => {
                self.take_crafting_output(shift_held);
            }
        }
    }

    fn transfer_to_slots(dest: &mut [Option<ItemStack>], stack: ItemStack) -> u8 {
        let mut rem = stack.count;
        let max_stack: u8 = if stack.block.is_damageable() { 1 } else { 64 };
        if max_stack > 1 {
            for slot in dest.iter_mut() {
                if let Some(existing) = slot {
                    if existing.block == stack.block
                        && existing.durability == stack.durability
                        && existing.meta_id == stack.meta_id
                        && existing.count < max_stack
                    {
                        let add = rem.min(max_stack - existing.count);
                        existing.count += add;
                        rem -= add;
                        if rem == 0 {
                            return 0;
                        }
                    }
                }
            }
        }
        for slot in dest.iter_mut() {
            if slot.is_none() {
                let add = rem.min(max_stack);
                *slot = Some(ItemStack::with_meta(
                    stack.block,
                    add,
                    stack.durability,
                    stack.meta_id,
                ));
                rem -= add;
                if rem == 0 {
                    return 0;
                }
            }
        }
        rem
    }

    fn load_recipe_into_3x3(&mut self, recipe_index: usize) {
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
        let grid_is_empty = self.player.inventory.crafting_3x3.iter().all(Option::is_none)
            && self.player.inventory.held_item.is_none();
        if !grid_is_empty {
            self.recipe_book_status = Some("Clear grid and hand first");
            return;
        }
        if recipe.width == 0
            || recipe.height == 0
            || recipe.width > 3
            || recipe.height > 3
            || recipe.pattern.len() != recipe.width * recipe.height
        {
            crate::log_error!(
                "CRAFTING",
                "Recipe {} does not fit the 3x3 table",
                recipe_index
            );
            self.recipe_book_status = Some("Recipe does not fit");
            return;
        }
        let ingredients_available = recipe.pattern.iter().flatten().all(|&ingredient| {
            let required = recipe
                .pattern
                .iter()
                .filter(|slot| **slot == Some(ingredient))
                .count() as u16;
            self.player.inventory.count_item(ingredient) >= required
        });
        if !ingredients_available {
            self.recipe_book_status = Some("Missing ingredients");
            return;
        }
        for ingredient in recipe.pattern.iter().flatten() {
            if !self.player.inventory.consume_item(*ingredient) {
                crate::log_error!(
                    "CRAFTING",
                    "Could not consume verified recipe ingredient {:?}",
                    ingredient
                );
                self.recipe_book_status = Some("Could not load recipe");
                return;
            }
        }
        for (index, ingredient) in recipe.pattern.iter().enumerate() {
            let row = index / recipe.width;
            let col = index % recipe.width;
            self.player.inventory.crafting_3x3[row * 3 + col] =
                ingredient.map(|block| ItemStack::new(block, 1));
        }
        self.recipe_book_open = false;
    }

    fn take_crafting_output(&mut self, shift_held: bool) {
        let (grid_size, pattern, result) = if self.crafting_table_open {
            (
                3u8,
                self.player
                    .inventory
                    .crafting_3x3
                    .iter()
                    .map(|s| s.map_or(0, |st| st.block.to_u8()))
                    .collect::<Vec<_>>(),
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
                    .collect::<Vec<_>>(),
                self.recipe_book
                    .match_grid(&self.player.inventory.crafting_2x2, 2, 2),
            )
        };
        let Some(res) = result else { return };
        if shift_held {
            let rem = self.player.inventory.add_stack(res);
            let added = res.count.saturating_sub(rem);
            if added == 0 {
                return;
            }
            if rem > 0 {
                // Undo partial insertion when inventory had fewer free slots than output count
                for _ in 0..added {
                    let _ = self.player.inventory.consume_item(res.block);
                }
                return;
            }
            crate::log_info!("CRAFTING", "Quick-crafted {}x {:?}", res.count, res.block);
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
            self.send_session_craft_recipe(grid_size, &pattern, 1, false);
            return;
        }
        let can_take = match self.player.inventory.held_item {
            None => true,
            Some(h) => !res.block.is_damageable() && h.block == res.block && h.count + res.count <= 64,
        };
        if !can_take {
            return;
        }
        crate::log_info!("CRAFTING", "Crafted {}x {:?}", res.count, res.block);
        let unlocked = self.achievements.record_crafted(res.count);
        self.process_achievement_unlocks(unlocked);
        let q_craft = self.quests.record_crafted(res.block, res.count);
        self.process_quest_completions(q_craft);
        self.record_collected_item(res.block);
        if let Some(h) = &mut self.player.inventory.held_item {
            h.count += res.count;
        } else {
            self.player.inventory.held_item = Some(res);
        }
        if self.crafting_table_open {
            RecipeBook::consume_grid(&mut self.player.inventory.crafting_3x3);
        } else {
            RecipeBook::consume_grid(&mut self.player.inventory.crafting_2x2);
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
