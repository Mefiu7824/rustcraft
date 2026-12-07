//! Stan gestów UI kontenerów (`ContainerGestureState`) oraz przenoszenie dopasowanych stosów.

use crate::features::blocks::BlockId;
use crate::features::player::{
    gather_matching_into_held, DoubleClickTracker, Inventory, ItemStack, SlotDragState,
};
use crate::features::world::{fuel_burn_time, smelting_result, ChestData, FurnaceData};

/// Jednolity klucz slotu we wszystkich ekranach kontenerów (`Inventory`, `Chest`, `Furnace`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ContainerSlotKey {
    Hotbar(usize),
    Main(usize),
    Crafting2x2(usize),
    Crafting3x3(usize),
    Armor(usize),
    Offhand,
    Chest(usize),
    FurnaceInput,
    FurnaceFuel,
}

/// Wspólny stan dragowania i dwukliku współdzielony przez ekrany ekwipunku, skrzyni i pieca.
#[derive(Clone, Debug)]
pub struct ContainerGestureState {
    pub clock_secs: f64,
    pub drag: SlotDragState<ContainerSlotKey>,
    pub clicks: DoubleClickTracker<ContainerSlotKey>,
}

impl Default for ContainerGestureState {
    fn default() -> Self {
        Self::new()
    }
}

impl ContainerGestureState {
    pub fn new() -> Self {
        Self {
            clock_secs: 0.0,
            drag: SlotDragState::new(),
            clicks: DoubleClickTracker::new(),
        }
    }

    pub fn tick(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 {
            self.clock_secs += dt as f64;
        }
    }

    pub fn reset(&mut self) {
        self.drag.clear();
        self.clicks.clear();
    }
}

/// Wkłada pojedynczy stos do docelowego zakresu slotów (najpierw dopełnia pasujące stosy, potem puste).
/// Zwraca pozostałą liczbę sztuk, która się nie zmieściła.
pub fn insert_stack_into_slice(dest: &mut [Option<ItemStack>], stack: ItemStack) -> u8 {
    let mut rem = stack.count;
    if rem == 0 || stack.block == BlockId::Air {
        return 0;
    }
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

/// Przenosi wszystkie stosy o danym `(block, meta_id)` ze `src` do `dst` (Shift+2×LPM).
pub fn transfer_matching_stacks(
    src: &mut [Option<ItemStack>],
    dst: &mut [Option<ItemStack>],
    block: BlockId,
    meta_id: u32,
) -> bool {
    if block == BlockId::Air {
        return false;
    }
    let mut moved_any = false;
    for slot in src.iter_mut() {
        let Some(st) = *slot else { continue };
        if st.block != block || st.meta_id != meta_id {
            continue;
        }
        let rem = insert_stack_into_slice(dst, st);
        if rem < st.count {
            moved_any = true;
            *slot = if rem > 0 {
                Some(ItemStack::with_meta(st.block, rem, st.durability, st.meta_id))
            } else {
                None
            };
        }
    }
    moved_any
}

/// Zwraca mutowalne referencje `(slot, held_item)` z rozłącznych pól `Inventory`.
pub fn inventory_slot_and_held_mut(
    inv: &mut Inventory,
    key: ContainerSlotKey,
) -> Option<(&mut Option<ItemStack>, &mut Option<ItemStack>)> {
    let slot = match key {
        ContainerSlotKey::Hotbar(i) => inv.hotbar.get_mut(i)?,
        ContainerSlotKey::Main(i) => inv.main.get_mut(i)?,
        ContainerSlotKey::Crafting2x2(i) => inv.crafting_2x2.get_mut(i)?,
        ContainerSlotKey::Crafting3x3(i) => inv.crafting_3x3.get_mut(i)?,
        ContainerSlotKey::Armor(i) => inv.armor.get_mut(i)?,
        ContainerSlotKey::Offhand => &mut inv.offhand,
        ContainerSlotKey::Chest(_) | ContainerSlotKey::FurnaceInput | ContainerSlotKey::FurnaceFuel => {
            return None;
        }
    };
    Some((slot, &mut inv.held_item))
}

/// Czy slot dopuszcza przeciąganie (LPM-drag, PPM-drag, ŚPM-drag) i zbieranie dwuklikiem.
#[inline]
pub const fn is_draggable_inventory_key(key: ContainerSlotKey) -> bool {
    matches!(
        key,
        ContainerSlotKey::Hotbar(_)
            | ContainerSlotKey::Main(_)
            | ContainerSlotKey::Crafting2x2(_)
            | ContainerSlotKey::Crafting3x3(_)
            | ContainerSlotKey::Offhand
    )
}

/// Zbiera wszystkie pasujące stosy z ekwipunku (hotbar, plecak, aktywna siatka craftingu, offhand) na kursor.
pub fn gather_inventory_into_cursor(inv: &mut Inventory, crafting_table_open: bool) -> bool {
    let grid = if crafting_table_open {
        &mut inv.crafting_3x3[..]
    } else {
        &mut inv.crafting_2x2[..]
    };
    let mut slots: Vec<&mut Option<ItemStack>> = Vec::with_capacity(10 + 27 + 9 + 1);
    slots.extend(inv.hotbar.iter_mut());
    slots.extend(inv.main.iter_mut());
    slots.extend(grid.iter_mut());
    slots.push(&mut inv.offhand);
    gather_matching_into_held(&mut inv.held_item, &mut slots)
}

/// Zwraca mutowalną referencję do pojedynczego slotu gracza odpowiadającego `ContainerSlotKey`.
pub fn inventory_slot_mut(inv: &mut Inventory, key: ContainerSlotKey) -> Option<&mut Option<ItemStack>> {
    inventory_slot_and_held_mut(inv, key).map(|(slot, _)| slot)
}

/// Rozłączny kontekst dla `LeftSplit` dragu między skrzynią a ekwipunkiem gracza.
pub struct ChestDragCtx<'a> {
    pub chest: &'a mut ChestData,
    pub inv: &'a mut Inventory,
}

/// Akcesor rozłącznych slotów skrzyni + ekwipunku gracza dla `LeftSplit` dragu.
pub fn chest_slot_mut<'b>(
    ctx: &'b mut ChestDragCtx<'_>,
    key: ContainerSlotKey,
) -> Option<&'b mut Option<ItemStack>> {
    match key {
        ContainerSlotKey::Chest(i) => ctx.chest.items.get_mut(i),
        other => inventory_slot_mut(ctx.inv, other),
    }
}

/// Rozłączny kontekst dla `LeftSplit` dragu między piecem a ekwipunkiem gracza.
pub struct FurnaceDragCtx<'a> {
    pub furnace: &'a mut FurnaceData,
    pub inv: &'a mut Inventory,
}

/// Akcesor rozłącznych slotów pieca + ekwipunku gracza dla `LeftSplit` dragu.
pub fn furnace_slot_mut<'b>(
    ctx: &'b mut FurnaceDragCtx<'_>,
    key: ContainerSlotKey,
) -> Option<&'b mut Option<ItemStack>> {
    match key {
        ContainerSlotKey::FurnaceInput => Some(&mut ctx.furnace.input),
        ContainerSlotKey::FurnaceFuel => Some(&mut ctx.furnace.fuel),
        other => inventory_slot_mut(ctx.inv, other),
    }
}

/// Zbiera pasujące stosy ze skrzyni, hotbaru i plecaka na kursor.
pub fn gather_chest_into_cursor(chest: &mut ChestData, inv: &mut Inventory) -> bool {
    let mut slots: Vec<&mut Option<ItemStack>> = Vec::with_capacity(27 + 10 + 27);
    slots.extend(chest.items.iter_mut());
    slots.extend(inv.hotbar.iter_mut());
    slots.extend(inv.main.iter_mut());
    gather_matching_into_held(&mut inv.held_item, &mut slots)
}

/// Zbiera pasujące stosy z wejścia/paliwa pieca, hotbaru i plecaka na kursor (bez `output`).
pub fn gather_furnace_into_cursor(furnace: &mut FurnaceData, inv: &mut Inventory) -> bool {
    let mut slots: Vec<&mut Option<ItemStack>> = Vec::with_capacity(2 + 10 + 27);
    slots.push(&mut furnace.input);
    slots.push(&mut furnace.fuel);
    slots.extend(inv.hotbar.iter_mut());
    slots.extend(inv.main.iter_mut());
    gather_matching_into_held(&mut inv.held_item, &mut slots)
}

fn try_insert_into_single_slot(slot: &mut Option<ItemStack>, item: &mut ItemStack) -> bool {
    if item.count == 0 {
        return false;
    }
    let max_stack: u8 = if item.block.max_durability() > 0 { 1 } else { 64 };
    match slot {
        Some(existing) => {
            if max_stack > 1
                && existing.block == item.block
                && existing.meta_id == item.meta_id
                && existing.count < max_stack
            {
                let to_add = item.count.min(max_stack - existing.count);
                if to_add > 0 {
                    existing.count += to_add;
                    item.count -= to_add;
                    return true;
                }
            }
            false
        }
        None => {
            let to_put = item.count.min(max_stack);
            *slot = Some(ItemStack::with_meta(
                item.block,
                to_put,
                item.durability,
                item.meta_id,
            ));
            item.count -= to_put;
            true
        }
    }
}

/// Shift+LPM z slotu gracza w piecu (zgodnie z Minecraftem):
/// 1) jeśli przedmiot można przetopić -> `furnace.input`,
/// 2) inaczej jeśli jest paliwem -> `furnace.fuel`,
/// 3) reszta przenosi się między `main` a `hotbar`.
pub fn shift_move_furnace_player_slot(
    src_is_hotbar: bool,
    src_idx: usize,
    inv: &mut Inventory,
    furnace: &mut FurnaceData,
) -> bool {
    let src_slot = if src_is_hotbar {
        inv.hotbar.get_mut(src_idx)
    } else {
        inv.main.get_mut(src_idx)
    };
    let Some(slot_ref) = src_slot else {
        return false;
    };
    let Some(mut item) = slot_ref.take() else {
        return false;
    };
    let initial_count = item.count;

    if smelting_result(item.block).is_some() {
        let _ = try_insert_into_single_slot(&mut furnace.input, &mut item);
    } else if fuel_burn_time(item.block).is_some() {
        let _ = try_insert_into_single_slot(&mut furnace.fuel, &mut item);
    }

    if item.count > 0 {
        let dst = if src_is_hotbar {
            &mut inv.main[..]
        } else {
            &mut inv.hotbar[..]
        };
        let rem = insert_stack_into_slice(dst, item);
        item.count = rem;
    }

    let moved_any = item.count < initial_count;
    if item.count > 0 {
        let restore_slot = if src_is_hotbar {
            &mut inv.hotbar[src_idx]
        } else {
            &mut inv.main[src_idx]
        };
        *restore_slot = Some(item);
    }
    moved_any
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_transfer_matching_stacks_moves_partial_and_full_with_meta() {
        let mut src = [
            Some(ItemStack::new(BlockId::Cobblestone, 20)),
            Some(ItemStack::new(BlockId::Dirt, 10)),
            Some(ItemStack::with_meta(BlockId::Cobblestone, 5, 0, 7)),
            Some(ItemStack::new(BlockId::Cobblestone, 64)),
        ];
        let mut dst = [None, Some(ItemStack::new(BlockId::Cobblestone, 50))];

        assert!(transfer_matching_stacks(&mut src, &mut dst, BlockId::Cobblestone, 0));
        // 50 + 14 -> 64 in dst[1], remaining 6 + 64 -> 64 in dst[0], remaining 6 stays in src[3].
        assert_eq!(dst[0], Some(ItemStack::new(BlockId::Cobblestone, 64)));
        assert_eq!(dst[1], Some(ItemStack::new(BlockId::Cobblestone, 64)));
        assert_eq!(src[0], None);
        assert_eq!(src[1], Some(ItemStack::new(BlockId::Dirt, 10)));
        assert_eq!(src[2], Some(ItemStack::with_meta(BlockId::Cobblestone, 5, 0, 7)));
        assert_eq!(src[3], Some(ItemStack::new(BlockId::Cobblestone, 6)));
    }

    #[test]
    fn test_gather_inventory_into_cursor_includes_crafting_and_offhand() {
        let mut inv = Inventory::new();
        inv.held_item = Some(ItemStack::new(BlockId::Planks, 10));
        inv.hotbar[0] = Some(ItemStack::new(BlockId::Planks, 15));
        inv.main[0] = Some(ItemStack::new(BlockId::Planks, 20));
        inv.crafting_2x2[1] = Some(ItemStack::new(BlockId::Planks, 5));
        inv.offhand = Some(ItemStack::new(BlockId::Planks, 4));

        assert!(gather_inventory_into_cursor(&mut inv, false));
        assert_eq!(inv.held_item, Some(ItemStack::new(BlockId::Planks, 54)));
        assert!(inv.hotbar[0].is_none());
        assert!(inv.main[0].is_none());
        assert!(inv.crafting_2x2[1].is_none());
        assert!(inv.offhand.is_none());
    }

    #[test]
    fn test_shift_move_furnace_player_slot_priority_and_fallback() {
        let mut inv = Inventory::new();
        let mut furnace = FurnaceData::new();

        // Smeltable item -> furnace input first.
        inv.main[0] = Some(ItemStack::new(BlockId::IronOre, 8));
        assert!(shift_move_furnace_player_slot(false, 0, &mut inv, &mut furnace));
        assert_eq!(furnace.input, Some(ItemStack::new(BlockId::IronOre, 8)));
        assert_eq!(inv.main[0], None);

        // Fuel-only item -> furnace fuel.
        inv.hotbar[0] = Some(ItemStack::new(BlockId::CoalOre, 4));
        assert!(shift_move_furnace_player_slot(true, 0, &mut inv, &mut furnace));
        assert_eq!(furnace.fuel, Some(ItemStack::new(BlockId::CoalOre, 4)));
        assert_eq!(inv.hotbar[0], None);

        // Wood smelts to CoalOre, so smelting_result takes priority over fuel_burn_time -> Hotbar when input occupied by IronOre.
        inv.main[1] = Some(ItemStack::new(BlockId::Wood, 3));
        assert!(shift_move_furnace_player_slot(false, 1, &mut inv, &mut furnace));
        assert_eq!(furnace.input, Some(ItemStack::new(BlockId::IronOre, 8)));
        assert_eq!(furnace.fuel, Some(ItemStack::new(BlockId::CoalOre, 4)));
        assert_eq!(inv.hotbar[0], Some(ItemStack::new(BlockId::Wood, 3)));
        assert_eq!(inv.main[1], None);

        // Non-smeltable, non-fuel item transfers between main and hotbar.
        inv.hotbar[1] = Some(ItemStack::new(BlockId::Dirt, 12));
        assert!(shift_move_furnace_player_slot(true, 1, &mut inv, &mut furnace));
        assert_eq!(inv.main[0], Some(ItemStack::new(BlockId::Dirt, 12)));
        assert_eq!(inv.hotbar[1], None);
    }

    #[test]
    fn test_chest_and_furnace_gather_respect_output_exclusion() {
        let mut chest = ChestData::new();
        let mut inv = Inventory::new();
        inv.held_item = Some(ItemStack::new(BlockId::Cobblestone, 10));
        chest.items[0] = Some(ItemStack::new(BlockId::Cobblestone, 25));
        inv.main[2] = Some(ItemStack::new(BlockId::Cobblestone, 5));
        assert!(gather_chest_into_cursor(&mut chest, &mut inv));
        assert_eq!(inv.held_item, Some(ItemStack::new(BlockId::Cobblestone, 40)));
        assert_eq!(chest.items[0], None);

        let mut furnace = FurnaceData::new();
        let mut inv2 = Inventory::new();
        inv2.held_item = Some(ItemStack::new(BlockId::IronIngot, 1));
        furnace.input = Some(ItemStack::new(BlockId::IronIngot, 2));
        furnace.output = Some(ItemStack::new(BlockId::IronIngot, 5));
        assert!(gather_furnace_into_cursor(&mut furnace, &mut inv2));
        // Input gathered, output untouched.
        assert_eq!(inv2.held_item, Some(ItemStack::new(BlockId::IronIngot, 3)));
        assert_eq!(furnace.input, None);
        assert_eq!(furnace.output, Some(ItemStack::new(BlockId::IronIngot, 5)));
    }
}
