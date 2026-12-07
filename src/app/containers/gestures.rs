//! Stan gestów UI kontenerów (`ContainerGestureState`) oraz przenoszenie dopasowanych stosów.

use crate::features::blocks::BlockId;
use crate::features::player::{
    gather_matching_into_held, DoubleClickTracker, Inventory, ItemStack, SlotDragState,
};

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
}
